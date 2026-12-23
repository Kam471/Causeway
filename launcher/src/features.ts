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

export type SwitchTier = 'player' | 'dev'

export interface Feature {
  name: string
  label: string
  hint: string
  /** the section it is listed in */
  group: GroupId
  /** player-facing switches show by default; dev switches hide behind the Developer toggle */
  tier: SwitchTier
  isNew: boolean
  /** false: not in the table below (a switch added to the script after this build) */
  known: boolean
  control: Control
}

export const GROUPS: { id: GroupId; label: string; hint: string }[] = [
  { id: 'new', label: 'Other', hint: 'Switches from your script without a built-in control' },
  { id: 'picture', label: 'Picture', hint: 'HDR, ray tracing, upscaling, camera' },
  { id: 'display', label: 'Display', hint: 'Resolution, window, monitor, HUD shape' },
  { id: 'performance', label: 'Performance', hint: 'Speed, memory and stutter' },
  { id: 'frames', label: 'Frame generation and shaders', hint: 'Streamline, DLSS, shader sets' },
  { id: 'input', label: 'Input and controller', hint: 'Keyboard, DualSense, prompts' },
  { id: 'audio', label: 'Audio', hint: 'Volume, reverb, buffer' },
  { id: 'game', label: 'Game and world', hint: 'Weather, photo mode, add-ons' },
  { id: 'diagnostics', label: 'Diagnostics and folders', hint: 'Logging, reports, where files go' },
]

const B: Control = { kind: 'bool' }
const INV: Control = { kind: 'bool', inverted: true }
const ZERO: Control = { kind: 'bool', zeroOff: true }
const PATH: Control = { kind: 'path' }
const num = (unit: string, more: Partial<Extract<Control, { kind: 'number' }>> = {}): Control => ({ kind: 'number', unit, ...more })
const pick = (...choices: Choice[]): Control => ({ kind: 'enum', choices })
const is = (label: string, val: string): Choice => ({ label, on: true, val })
const unset = (label: string): Choice => ({ label, on: false })

type Meta = [label: string, home: GroupId, hint: string, control: Control, tier?: SwitchTier]

/* Curated player-facing settings shown by default on the Switches page.
 * Everything else (rollback INV switches, diagnostics, probes, A/B experiments
 * and internal tuning) defaults to tier: 'dev' and stays searchable via
 * Search, Ctrl+K, Changed, or the Developer filter pill. */
const PLAYER_SWITCHES: ReadonlySet<string> = new Set([
  // Display
  'LARP_RESOLUTION',
  'LARP_WINDOW_MODE',
  'LARP_FULLSCREEN',
  'LARP_MONITOR',
  'LARP_ULTRAWIDE_HUD',
  'LARP_NO_TEARING',
  'LARP_SWAPCHAIN_BUFFERS',
  // Picture
  'LARP_HDR',
  'LARP_HDR_PAPER_WHITE',
  'LARP_HDR_METADATA',
  'LARP_RAY_TRACING',
  'LARP_RT_PRESET',
  'LARP_UPSCALER',
  'LARP_UPSCALER_SCALE',
  'LARP_DLSS_PRESET',
  'LARP_DLSS_RR_PRESET',
  'LARP_FSR_VERSION',
  'LARP_FSR_AUTO_EXPOSURE',
  'LARP_FSR_PRE_EXPOSURE',
  'LARP_ANISOTROPY',
  'LARP_FULL_REFLECTIONS',
  'LARP_FIRST_PERSON',
  'LARP_RR_RAW',
  'LARP_RT_ULTRA',
  // Frame generation & overlay
  'LARP_FRAME_GENERATION',
  'LARP_FRAME_GENERATOR',
  'LARP_SL_BUFFERS',
  'LARP_VSYNC',
  'LARP_REFLEX_SLEEP',
  'LARP_REFLEX_LIMIT',
  'LARP_FRAME_WARP',
  'LARP_PERF_OVERLAY',
  'LARP_PANEL_KEY',
  'LARP_PANEL_CORNER',
  'LARP_PANEL_COLOR',
  'LARP_PANEL_SCALE',
  'LARP_PANEL_OPACITY',
  'LARP_PANEL_ROWS',
  'LARP_SHADER_REPLACE',
  // Performance & memory
  'LARP_KEPT_MIPS_MB',
  'LARP_CORES',
  'LARP_WARM',
  'LARP_PIPELINE_WORKERS',
  // Input & controller
  'LARP_KEYBOARD',
  'LARP_CONTROLS',
  'LARP_PROMPTS',
  'LARP_KEY_PROMPTS',
  'LARP_NATIVE_ACTIONS',
  'LARP_KEYBOARD_DRIVING',
  'LARP_FLIGHT_KEYS',
  'LARP_FLIGHT_MOUSE',
  'LARP_WALK_KEY',
  'LARP_ADS_SENS',
  'LARP_MOUSE_SENS_VEHICLE',
  'LARP_PAD_DEADZONE',
  'LARP_PAD_TUNE',
  'LARP_PAD_FACE',
  'LARP_PAD_VIBRATION',
  'LARP_RUMBLE',
  'LARP_GYRO_AIM',
  'LARP_DS_TOUCHPAD',
  'LARP_DS_TRIGGERS',
  'LARP_DS_HAPTICS',
  'LARP_DS_PS5_FEEL',
  'LARP_DS_TRIGGER_RUMBLE',
  'LARP_DS_TRIGGER_STRENGTH',
  'LARP_FIRST_PERSON_KEY',
  'LARP_PAD_HIDES_CURSOR',
  // Audio
  'LARP_AUDIO_GAIN',
  'LARP_AUDIO_REVERB',
  'LARP_AUDIO_BUFFER_MS',
  // Game & world
  'LARP_WEATHER_FIX',
  'LARP_RAIN_FIX',
  'LARP_WEATHER_ROWS',
  'LARP_EXIT_GAME',
  'LARP_KEEP_AWAKE',
  'LARP_NATIVE_MODS',
  'LARP_COOP',
  'LARP_COOP_NAME',
  'LARP_PHOTO',
])

/* every switch of the daily script (launch-200-fix.ps1 as of ab-1220), read from its lines and
 * their comments. A name that is not here gets a generic row and lands in "new". */
export const META: Record<string, Meta> = {
  // v47 to v52. Keep automatic device decisions distinct from forced values.
  LARP_QUAD_FAINT_HIDE: ['Faint edge cleanup', 'picture', 'Hide stray nearly transparent shapes during fades.', INV],
  LARP_KEPT_HOLE_CREDIT: ['Texture memory accounting', 'performance', 'Exclude unusable gaps when estimating free space on smaller cards.', INV],
  LARP_DROP_HOLD_MS: ['Texture detail hold', 'performance', 'Keep detail for 2 s with at least 15 GiB of VRAM. Zero turns the hold off.', num('ms', { min: 0, step: 100, unset: '' })],
  LARP_TITLE_WINDOW: ['Game window detection', 'display', 'Prefer the game window when more than one window is open.', INV],
  LARP_HDR_UI_PREMULT: ['HDR menu edges', 'picture', 'Correct transparency around text and interface edges in HDR.', INV],
  LARP_MIPS_COMPLETE_REPAIR: ['Repair streamed textures', 'picture', 'Fill missing levels when a texture finishes loading.', INV],
  LARP_WATCH_AFTER_WRITE: ['Texture write order', 'performance', 'Update texture tracking after a write finishes.', INV],
  LARP_PIECES_OVERLAP_REPORT: ['Report overlapping copies', 'diagnostics', 'Check for overlapping upload pieces. Can slow down loading.', B],
  LARP_BUDGET_FIT: ['Flexible VRAM planning', 'performance', 'Allow a planning margin above the Windows VRAM budget. Try off for stalls.', INV],
  LARP_LAYOUT_CACHE: ['Remember texture layouts', 'performance', 'Reuse texture layout calculations during streaming.', INV],
  LARP_PLACED_RT: ['Dedicated render heaps', 'performance', 'Auto uses dedicated heaps for eligible render targets on RTX 50 cards.', pick(unset('Auto'), is('On', '1'), is('Off', '0'))],
  LARP_ALIAS_OWN: ['Scene color isolation', 'picture', 'Auto separates scene colors when space allows. Always may use more VRAM.', pick(unset('Auto'), is('Off', 'off'), is('Always', '26'))],
  LARP_ALIAS_HEADROOM: ['Check isolation headroom', 'performance', 'Allow automatic scene color isolation only when the extra pages fit.', INV],
  LARP_SCALE_NAMES: ['Named render scales', 'picture', 'Accept the same mode names as F10 in launch scripts. Numeric scales still work.', INV],
  LARP_PRESENT_GAPS: ['Output intervals', 'frames', 'Show NGX, FSR and MVFG submission intervals in the FPS monitor.', INV],
  LARP_NGX_HANDOFF: ['Space NGX groups', 'frames', 'Reduce short and long gaps between picture groups on the direct NGX queue.', INV],
  LARP_CRASH_RECORD: ['Keep crash reports together', 'diagnostics', 'Group the header and text when several threads fail at once.', INV],
  LARP_ALIAS_SWEEP: ['Faster alias packing', 'performance', 'Skip blocked addresses when laying out shared graphics memory on load and reset.', INV],
  LARP_FENCE_TARGET: ['Finish waits at the signal', 'performance', 'Resume when the requested signal lands, even if later work is still queued.', INV],
  LARP_URGENT_READS: ['Urgent reads first', 'performance', 'Prefer time-sensitive reads when two queues have equal service time.', INV],
  LARP_STREAMED_RANGES: ['Reuse placement ranges', 'performance', 'Skip a memory copy when a streamed placement has no empty sections.', INV],
  LARP_UPLOAD_CURSOR: ['Track pending uploads', 'performance', 'Check only new entries when more textures arrive during a read.', INV],
  LARP_SHADOW_EDGES: ['Stream GPU changes', 'performance', 'On AVX2 systems, merge changed ranges without building a temporary list.', INV],
  LARP_NGX_OVERLAP: ['Balance NGX 4×', 'frames', 'Count the first copy wait once when spacing direct NGX 4× frames.', INV],
  LARP_RT_DECODE_POOL: ['Reuse ray tracing pages', 'performance', 'Reuse geometry buffers. Keep fewer when memory is tight.', INV],
  LARP_MIPS_CPU_DETILE_ONCE: ['Single texture unpack', 'performance', 'Avoid unpacking the largest texture level twice on the CPU.', INV],
  LARP_DSTORAGE_DIRECT_MIP: ['Direct texture reads', 'performance', 'Read uncompressed texture levels straight into their destination.', INV],
  LARP_BUFFER_SEQ_ISOLATE: ['Independent buffer tracking', 'performance', 'Keep buffer lookups valid when only a texture changed.', INV],
  LARP_IA_DEDUP: ['Skip repeated mesh bindings', 'performance', 'Avoid sending the same vertex and index bindings again.', INV],
  LARP_RR_FEATURE_RESET: ['Reset reconstruction history', 'picture', 'Start DLSS Ray Reconstruction with clean history after changing modes.', INV],
  LARP_RT_INSTANCE_SANITIZE: ['Invalid geometry guard', 'picture', 'Skip invalid ray tracing instances before they reach the GPU.', INV],
  LARP_NGX_RELEASE_ASYNC: ['Background DLSS cleanup', 'performance', 'Retire replaced NVIDIA features away from the render thread.', INV],
  LARP_RAIN_ATMOSPHERE_SYNC: ['Match skies to rain', 'game', 'Keep haze and sky color in sync with precipitation when Rain is enabled.', INV],
  LARP_MENU_SIDES: ['Ultrawide menu edges', 'display', 'Extend menu effects into the side areas of a wide screen.', INV],
  LARP_COPY_SLABS_LATE_FIX: ['Late upload recovery', 'performance', 'Recover when the background upload pool is late supplying memory.', INV],
  LARP_RR_KEEP_USABLE_GBUFFER: ['Keep reconstruction guides', 'picture', 'Preserve valid surface data during short rendering changes.', INV],
  LARP_RR_GBUFFER_LOG_MS: ['Guide log interval', 'diagnostics', 'Time between repeated reconstruction guide messages. Zero logs every change.', num('ms', { min: 0, step: 100, unset: '5000' })],
  LARP_CARDMEM_REPORT: ['VRAM report', 'diagnostics', 'Log local and shared video memory pressure during the run.', INV],
  LARP_HITCH_UNATTRIBUTED: ['Flag unexplained stalls', 'diagnostics', 'Mark long frames when no measured layer stage accounts for them.', INV],
  LARP_SL_TOKEN_CACHE: ['Reuse Streamline tokens', 'frames', 'Reuse the token for a frame while several frames overlap.', INV],
  LARP_RR_HOLD_FRAMES: ['Guide hold time', 'picture', 'Retain reconstruction guides during brief gaps. Zero disables the hold.', num('frames', { min: 0, max: 60, step: 1, unset: '8' })],
  LARP_UI_AREA_FILTER: ['Menu downsampling', 'picture', 'Filter interface details when shrinking the picture.', INV],
  LARP_SL_STALL_RESTART: ['Recover stalled frame generation', 'frames', 'Check for a silent foreground stall after 90 presents. Off waits 600 presents.', INV],
  LARP_DSTORAGE_SPLIT_RETRY: ['Retry large reads in parts', 'performance', 'Split large file reads when Windows runs low on resources.', INV],
  LARP_DRIVER_CACHE_WARM: ['Warm the driver cache', 'frames', 'Auto prepares and holds startup for the NVIDIA cache during loading.', pick(unset('Auto'), is('On', '1'), is('Off', '0'))],
  LARP_NVPROFILE_PRESERVE_HEAP: ['Keep NVIDIA heap setting', 'performance', 'Preserve the existing shader heap setting when the NVIDIA profile is updated.', INV],
  LARP_WORKER_STACK_MB: ['Worker stack size', 'performance', 'Auto uses 8 MiB on Windows and 64 MiB on Wine. Zero uses the OS default.', num('MiB', { min: 0, step: 1, max: 128, unset: '' })],
  LARP_PAGER_SLOT_REST: ['Wait for idle upload slots', 'performance', 'Avoid reusing a paging slot until its previous work has finished.', INV],
  LARP_SL_FRESH_OPTIONS: ['Retry after a refused pause', 'frames', 'Retry Streamline on resume after a refusal. Memory retries are rate limited.', INV],
  LARP_PRESSURE_RELIEF: ['Release VRAM under pressure', 'performance', 'At the VRAM limit, let texture drops through and release spare RT pages.', INV],
  LARP_PAGING_SHED: ['Recover from slow paging', 'performance', 'After 50 ms of paging on a full card, release spare memory sooner.', INV],
  LARP_DESCRIPTOR_FAST: ['Faster descriptor copies', 'performance', 'Keep small graphics copies off the heap and reuse texture lookups.', INV],
  // display
  LARP_RESOLUTION: ['Resolution', 'display', 'Use Game settings → Graphics for supported sizes. Applies on restart.', { kind: 'text' }],
  LARP_FULLSCREEN: ['Window', 'display', 'Borderless covers the whole monitor', pick(is('Borderless', 'on'), unset('Window'))],
  LARP_MONITOR: ['Monitor', 'display', 'A number or a device name. Empty = the primary monitor', { kind: 'text', unset: 'Primary' }],
  LARP_ULTRAWIDE_HUD: ['Ultrawide HUD', 'display', 'HUD in the corners of a 32:9 screen. Turn off if it looks stretched', B],
  LARP_BORDERLESS_EXACT: ['Borderless covers the monitor', 'display', 'The borderless window always covers the whole monitor', B],
  LARP_NO_TEARING: ['No tearing', 'display', 'VSync-style presents', B],
  LARP_D3DMETAL: ['D3DMetal compatibility', 'display', 'Use compatible texture, shader, buffer and depth paths with D3DMetal', B],

  // picture
  LARP_HDR: ['HDR10', 'picture', 'HDR output when Windows HDR is on', B],
  LARP_HDR_PAPER_WHITE: ['HDR menu brightness', 'picture', 'How bright menus and HUD are in HDR', num('nits', { min: 80, max: 500, step: 10, slider: true })],
  LARP_HDR_METADATA: ['HDR mastering info', 'picture', 'Sent to the monitor, which may tone map differently. Compare', B],
  LARP_RAY_TRACING: ['Ray tracing', 'picture', 'Off: no ray tracing, fastest. Lighter: no RT shadows. Full: both on', pick(is('Lighter', 'reduced'), is('Off', 'off'), unset('Full'))],
  LARP_UPSCALER_SCALE: ['Render scale', 'picture', '0.5 is Performance. Lower is faster and softer', num('x', { step: 0.01 })],
  LARP_DEPTH_PSO_WAIT: ['Shadows wait for their shaders', 'picture', 'No missing shadows early on. Can stutter on a cold cache', B],
  LARP_QUAD_VARIANT_WAIT: ['Wait for quad shader variants', 'picture', 'Off = draw with the base shader meanwhile', B],
  LARP_FIRST_PERSON: ['First person', 'picture', 'Also in the F10 menu, display > camera', B],
  LARP_WATER_TAA_SKIP: ['No blue streaks on shore lines', 'picture', 'Skips the water reflection resolve', B],
  LARP_WATER_CLEAR: ['Clear water targets', 'picture', 'Zeroes the water simulation targets on the card where the title clears them', ZERO],
  LARP_ANISOTROPY: ['Texture filtering', 'picture', 'Minimum anisotropy on angled textures. Higher levels can cost GPU time', pick(is('2x', '2'), is('4x', '4'), is('8x', '8'), is('16x', '16'), unset('Original'))],
  LARP_FULL_REFLECTIONS: ['Full-detail reflections', 'picture', 'Trace reflections on the full grid at every quality level. Costs GPU time', B],
  LARP_SAMPLER_UPSCALER_BIAS: ['Texture sharpness', 'picture', 'Off by default. Opt in to keep the title upscaler LOD bias on material samplers', B],
  LARP_RR_CAMERA_RH: ['Right-handed RR camera', 'picture', 'Off by default. Right-handed RR camera matrix A/B sanity check', B],
  LARP_RR_DECODE_RING: ['RR guide decode ring', 'picture', 'On by default. Keep several RR guide output sets by VRAM and render size', INV],
  LARP_SAMPLER_POINT_1X: ['One-tap point samplers', 'picture', 'A console point sampler at 1x anisotropy stays a point tap instead of filtering', ZERO],
  LARP_SOFT_RT: ['Software ray tracing', 'picture', 'Skips hardware ray tracing for cards without it (slower). Clear the shader cache', B],

  // performance
  LARP_ALIAS_SHARE: ['Pack alias copies', 'performance', 'Share texture copies to save VRAM. Turn off if surfaces look wrong.', ZERO],
  LARP_VIEW_SLACK: ['View slack past buffer copies', 'performance', 'Views reach up to 4096 bytes past their count, still clamped to the host copy', ZERO],
  LARP_KEPT_OVER_DROP: ['Drop kept textures when over target', 'performance', 'Kept mip textures go oldest first while over target, at most 64 MiB a frame', ZERO],
  LARP_RT_REFIT_LEASE: ['Ray tracing refit lease', 'performance', 'Experimental opt-in: refits that do not fit build in layer memory; 1 = on', ZERO],
  LARP_SMALL_CARD_HEAPS: ['Small-card heap sizing', 'performance', 'On: 32 MiB card heaps and tighter spares for 8 GB cards; 0 = old sizes', ZERO],
  LARP_ALLOW_NO_RT: ['Run without ray tracing hardware', 'performance', 'Runs on cards below ray-tracing tier 1.1 instead of exiting with code 78', B],
  LARP_TEX_MEDIUM_KB: ['Medium texture heap threshold', 'performance', 'Textures up to this size get medium heaps of their own. 0 = with the large ones', num('KB', { step: 256, unset: '2048' })],
  LARP_KEPT_MIPS_MB: ['Kept texture cache', 'performance', 'Cap on kept texture detail levels. 0 = keep nothing, empty = auto', num('MB', { step: 256, unset: 'Auto' })],
  LARP_RT_FAST_TRACE: ['Ray tracing structures', 'performance', 'How they are built. Same picture either way', pick(is("Game's own", '0'), is('Fast to trace', '1'), is('Every build', '2'))],
  LARP_F16_NATIVE: ['Short 16-bit math', 'performance', 'Same result, shorter shaders. A change rebuilds the shader cache', B],
  LARP_MESH_EXACT: ['Exact mesh counts', 'performance', 'Mesh shaders pass their real vertex and primitive counts', B],
  LARP_BUFFER_AHEAD: ['Prepare buffers early', 'performance', 'Prepare GPU buffers before the first draw needs them.', B],
  LARP_BUFFER_GUARD: ['Check queued buffers', 'performance', 'Skip stale requests and count each pending GPU buffer once.', INV],
  LARP_HEAP_AHEAD: ['Reserve buffer heaps', 'performance', 'Prepare spare memory for new buffers in the background.', B],
  LARP_COPY_SLABS: ['Copy slabs', 'performance', 'Extras pack. Verify is the proven value, with one maker on', pick(is('Verify', 'verify'), unset('Off'))],
  LARP_ONE_MAKER: ['One maker', 'performance', 'Extras pack. Goes with copy slabs', B],
  LARP_VIEW_SHAPES: ['View shapes', 'performance', 'Extras pack', B],
  LARP_RECORD_SIDE: ['Record side', 'performance', 'Extras pack', B],
  LARP_RECORD_SIDE_PARTS: ['Record side parts', 'performance', 'Extras pack', pick(is('Priority', 'priority'), unset('Off'))],
  LARP_VIEW_FINISH_GUARD: ['View finish guard', 'performance', 'Extras pack. Leaves a missing entry out instead of crashing', B],
  LARP_HEAPFEED_PRUNE: ['Drop covered heap copies', 'performance', 'Skips copies that a later copy covers whole', B],
  LARP_HEAP_LOCK_ALLOC: ['Lean heap-copy tracking', 'performance', 'CPU side: shared-range heap copies need no tree nodes while tracked', INV],
  LARP_WIDE_FILLS: ['Batched upload fills', 'performance', 'CPU saver. Off = one fill at a time', ZERO],
  LARP_TEXTURE_AT_CACHE: ['Texture lookup cache', 'performance', 'CPU saver. Off = the shared map each time', ZERO],
  LARP_KEEP_DRAWN_PIPELINES: ['Keep drawn shaders warm', 'performance', 'Turn off if the warmup in the menu feels too slow', INV],
  LARP_HOLD_CLOCKS: ['Full CPU speed in the background', 'performance', 'Windows keeps the game fast while its window is not in front', B],
  LARP_SUBMIT_EARLY_UNLOCK: ['Submit without waiting', 'performance', 'Other threads submit while one waits. Only acts under heavy load', B],
  LARP_MESH_WARM: ['Warm mesh shaders', 'performance', 'Fewer first-use stalls', B],
  LARP_MIPS_PRECREATE: ['Textures made ahead', 'performance', 'Fewer streaming stalls', B],
  LARP_FRAME_SPIN: ['Frame wait margin', 'performance', 'Set to zero to sleep normally. Turn off yielding to spin for this margin.', num('µs', { min: 0, max: 3000, step: 100, unset: '0' })],
  LARP_TWIN_SKIP: ['Skip unused depth copies', 'performance', 'Picture risk: turn off if depth flickers', B],
  LARP_RT_BATCH: ['Batched ray tracing upload', 'performance', 'Off = the old upload', INV],
  LARP_DRAW_SCRATCH: ['Reuse draw buffers', 'performance', 'CPU side: draw staging is reused, not made per draw', B],
  LARP_CONST_WORDS: ['Inline root constants', 'performance', 'CPU side: small root constants kept inline', B],
  LARP_BARRIER_BATCH: ['Batched barriers', 'performance', 'CPU side: back-to-back barriers sent as one call', B],
  LARP_BUFOBJ_DIFF: ['Upload only changed buffer chunks', 'performance', 'Untested: may freeze or break geometry', B],
  LARP_CLAMP_SCOPED: ['Scoped indirect-draw clamp', 'performance', 'Off by default: no FPS gain and more long frames in tests', B],
  LARP_ROOTSIG_CACHE: ['Shared root signatures', 'performance', 'Off by default: no FPS gain and more long frames in tests', B],
  LARP_MAINT_BATCH: ['Batched upkeep lists', 'performance', 'Off by default: no FPS gain and more long frames in tests', B],
  LARP_PAGER_BACKOFF: ['Calmer memory waits', 'performance', 'Waits 1 ms instead of spinning a core. Less streaming stutter', B],
  LARP_ARENA_KEEP: ['Kept freed memory', 'performance', 'Freed pages kept ready. Fewer streaming stalls', num('MB', { min: 64, max: 1024, step: 64, slider: true })],
  LARP_ALIAS_DIRECT: ['One-step texture copies', 'performance', 'Off by default: waits for a look test', B],
  LARP_FF_DEDUP: ['Skip unchanged draw state', 'performance', 'CPU side: unchanged viewport, scissor and blend state is not sent again', B],
  LARP_FEED_UNLOCKED_COPY: ['Unlocked heap copies', 'performance', 'CPU side, experimental: fed-heap bytes copied with the lock released', B],
  LARP_NO_BG_SHADER_WORK: ['No background shader work', 'performance', 'CPU side: stops D3D12 re-optimising shaders. May need developer mode', B],
  LARP_VIEWPASS_AHEAD: ['View pass on its own thread', 'performance', 'Experimental: may show stale geometry', B],
  LARP_PIPELINE_BUDGET_NEWEST: ['Shader wait goes to the newest frame', 'performance', 'The per-frame shader wait budget belongs to the newest frame', B],

  // frame generation and shaders
  LARP_FG_ONE_LIST: ['Frame generation in one pass', 'frames', 'Tested neutral on this PC. Try it', B],
  LARP_RT_PRESET: ['Faster ray tracing', 'picture', 'Fast lowers some ray tracing and shadow settings to save GPU time.', pick(is('Fast', 'fast'), unset('Normal'))],
  LARP_UPSCALER: ['Upscaler', 'picture', 'DLSS on RTX, FSR on AMD/Intel (DLSS/RR picks give FSR there)', pick(unset('Auto'), is('DLSS', 'dlss'), is('FSR', 'fsr'), is('Game upscaler', 'off'), is('Ray Reconstruction', 'dlss-rr'))],
  // FSR path only: these three act inside FSR upscale context create/dispatch, also after DLSS fell back to FSR on AMD/Intel; inert under DLSS, and they do not change FSR frame generation.
  LARP_FSR_VERSION: ['FSR version', 'picture', 'FSR path only. Auto = newest offered (FSR 4 where available, else 3.1)', pick(unset('Auto (newest)'), is('FSR 3.x', '3'), is('FSR 3.1', '3.1'), { label: 'FSR 4.0.2', on: true, val: '4.0.2', warn: 'Only where the card/runtime offers FSR 4; otherwise newest is used' })],
  LARP_FSR_AUTO_EXPOSURE: ['FSR auto exposure', 'picture', 'FSR path only. Off fixes FSR 4 dark shadows; pair with pre-exposure 0.25', pick(is('Off (fixed exposure)', '0'), unset('Auto (title)'))],
  LARP_FSR_PRE_EXPOSURE: ['FSR pre-exposure', 'picture', "FSR path only. Fixed pre-exposure per frame; 0.25 pairs with auto off", num('', { min: 0.05, max: 4, step: 0.05, unset: "Title's" })],
  LARP_DLSS_RR_PRESET: ['Ray Reconstruction model', 'picture', 'Choose the Ray Reconstruction preset independently of DLSS Super Resolution.', pick(unset('Auto'), is('D', 'D'), is('E', 'E'), is('F', 'F'))],
  LARP_CARD_COPY_INDEX: ['GPU copy planning', 'performance', 'Keep short copy lists inline and index longer lists for faster conflict checks.', INV],
  LARP_DLSS_PRESET: ['DLSS model', 'picture', 'K is faster on RTX 50, M a touch sharper', pick(is('K', 'K'), unset('M'))],
  LARP_DLSS_INPUT_GUARDS: ['DLSS input guards', 'picture', 'On by default. The DLSS feature render size is held to the output size', INV],
  LARP_SHARPEN_UPSCALED: ['Sharpen upscaled picture', 'picture', 'On by default. No sharpening set means a light 0.2; 0 = old off', INV],
  LARP_SHARPEN_HDR_SAFE: ['Guard HDR sharpening', 'picture', 'On by default. No sharpening on DLSS linear-HDR; 0 = old HDR pass', INV],
  LARP_RR_KEEP_LARGER_GBUFFER: ['Keep larger G-buffer', 'picture', 'Off by default. On: a smaller bind keeps the fresh larger G-buffer', ZERO],
  LARP_RR_SPEC_ALBEDO: ['RR specular albedo', 'picture', 'Ray Reconstruction only. Env BRDF is default; F0 restores bare decode', pick(unset('Environment BRDF (default)'), is('Bare F0', 'f0'), is('Environment BRDF', 'envbrdf'))],
  LARP_RR_SANITIZE_COLOR: ['Sanitize RR color input', 'picture', 'On by default. Sanitize non-finite color/guide inputs for Ray Reconstruction', INV, 'dev'],
  LARP_DLSS_RR_MASK: ['DLSS RR bias mask', 'picture', 'Bias mask on by default. Set off to disable the RR bias mask', pick(unset('Bias (default)'), is('Off', 'off'), is('Bias', 'bias')), 'dev'],
  LARP_DLSS_JITTER_32: ['DLSS 32-phase jitter', 'picture', 'On by default. Use the 32-phase jitter sequence for DLSS', INV, 'dev'],
  LARP_RR_REACTIVE_MASK: ['RR reactive mask', 'picture', 'Ray Reconstruction only. Mask from bright pixels; off by default', B],
  LARP_RR_MOIRE_FIX: ['RR moire fix', 'picture', 'Ray Reconstruction only, with envbrdf above. Signed angle fix', B],
  LARP_REFLEX: ['NVIDIA Reflex', 'frames', 'Low latency pacing mode for supported NVIDIA GPUs.', pick(unset('Auto'), is('Off', 'off'), is('On', 'on'), is('On + Boost', 'boost'))],
  LARP_REFLEX_SLEEP: ['Reflex wait', 'frames', 'Wait every tick or only when frames queue up. Skip can increase latency.', pick(unset('On'), is('Adaptive', 'depth'), is('Skip', '0'))],
  LARP_REFLEX_RESET_DEFER: ['Reflex mode changes', 'frames', 'On by default. Mode changes wait for a pinned frame', INV],
  LARP_REFLEX_SUBMIT_FINAL: ['Reflex submit end at final signal', 'frames', 'Off by default. SubmitEnd waits for the final signal', B],
  // ab-1224..1226 (12-10)
  LARP_LAND_SPLIT: ['Split land drawing', 'performance', 'Land drawn in smaller pieces. Not slower here', B],
  LARP_SCOPED_COPY_BARRIER: ['Narrower copy waits', 'performance', 'Copies wait only for their own buffer', B],
  LARP_PATCH_INSERTQ: ['Insertq crash fix', 'performance', 'Runs two old AMD CPU steps natively. Fixes a crash', B],
  LARP_DS_LIGHTBAR_TITLE: ['DualSense light bar', 'input', 'The light bar follows the game', B],
  LARP_DS_RUMBLE_CURVE: ['DualSense rumble', 'input', 'PS5 style motor split on a DualSense', B],
  LARP_LATENCY_REPORT: ['Reflex PC latency', 'diagnostics', 'Sample simulation to GPU completion every 5 s for F9, monitor and history.', B],
  LARP_REFLEX_STATE_GATE: ['Reflex reports without jams', 'diagnostics', 'On by default. Streamline Reflex calls take turns; 0 = old unsynchronized calls', INV],
  LARP_TDR_ADVICE: ['Removal advice in the log', 'diagnostics', 'On by default. Better removal advice; 0 = old report', INV],
  LARP_BCPACK_AVX2: ['Faster texture decode', 'performance', 'AVX2 texture decoding. Same result', B],
  LARP_JOIN_WAKE: ['Job wake up', 'performance', 'Wake worker threads sooner. Slower on the test PC.', INV],
  LARP_FEED_DIRECT: ['Direct feed', 'performance', 'Off: slower here', B],
  LARP_DRAW_FAST: ['Fast draws', 'performance', 'Off: no gain, more hitches', B],
  LARP_JOB_FUTEX: ['Job waits', 'performance', 'Off: slower here', B],
  LARP_REFLEX_LIMIT: ['Reflex FPS limit', 'frames', 'Let Reflex follow the base cap. A custom Reflex limit takes priority.', B],
  LARP_ASYNC_COMPUTE: ['Async compute', 'performance', 'Off: no gain here', B],
  LARP_COALESCE_SENDS: ['Merged sends', 'performance', 'Off: no gain here', B],
  LARP_SUBMIT_FAST: ['Submit fast paths', 'performance', 'Off by default. Fewer locks and allocations on the submit thread; 1 = on', B],
  LARP_OPT_FENCE_WAIT: ['Fence wait', 'performance', 'On by default. 0 measured slower', INV],
  LARP_FENCE_LATCH: ['Fence wait latch', 'performance', 'On by default. A reached fence wait stays reached after a rewind', INV],
  LARP_PIECES_UPLOAD_ACCOUNT: ['Pieces upload accounting', 'performance', 'On by default. Takes deduct only queued bytes; cancels wake waiters', INV],
  LARP_PIECES_RELEASE_TAKE: ['Fast streamed-geometry release', 'performance', 'On by default. A whole-page release takes each page list once', INV],
  LARP_CARD_BARRIERS: ['Card constants copy barriers', 'performance', 'On by default. Scoped copy barriers, no global UAV drain (Vodka)', INV],
  LARP_DESC_TABLE_EPOCH: ['Direct descriptor table refresh', 'performance', 'On by default. Direct view writes refresh cached tables (Vodka)', INV],
  LARP_DESC_REBIND: ['Descriptor refresh extent guard', 'performance', 'On by default. Refreshes clamp to the logical buffer extent (larp PR 6873)', INV],
  LARP_DESC_SUBMIT_REBIND: ['Submission-time buffer rebind', 'performance', 'Off by default. Buffer views rebind at submission (larp PR 6873); 1 = on', B],
  LARP_DESC_SNAPSHOT_RELEASE: ['Descriptor heap list reuse', 'performance', 'On by default. Heap makes and drops stop leaking list copies (Vodka PR 2886)', INV],
  LARP_ALTENTER_FIX: ['Alt+Enter fullscreen guard', 'display', 'On by default. Stops DXGI Alt+Enter behind the Streamline proxy (Vodka)', INV],
  LARP_FAST_TURN_MV: ['Fast-turn motion vectors', 'frames', 'On by default. Fast mouse turns stop doubling silhouettes (larpcity #3362)', INV],
  LARP_STARTUP_EXEC_IN_PLACE: ['Startup executable in place', 'performance', 'On by default. Patched in its own memory, not twice (larpcity PR 6868)', INV],

  LARP_SRV_REFUSAL_FIX: ['Refused buffer views', 'performance', 'On by default. A refused buffer SRV clears its slot, not the stale view', INV],
  LARP_STREAM_8GB_HEADROOM: ['8 GB stream-pool headroom', 'performance', 'On by default. Auto pool under 10 GiB: room less 4 GiB, at least 2400 MB', INV],
  LARP_CARD_NONLOCAL_PRESSURE: ['Shared-memory pressure guard', 'performance', 'On by default. At 95% shared use, copies stop past 75% local use', INV],
  LARP_CARDMEM_ZERO_BUDGET: ['Zero VRAM budget guard', 'performance', 'On by default. A zero DXGI budget counts as no limit, not over target', INV],
  LARP_STAGE_SLOT_RECLAIM: ['Stage slot reclaim on thread exit', 'performance', 'On by default. Exited threads give back unused staging slots', INV],
  LARP_STAGE_EMPTY_SET_FAST: ['Empty staging sets finish at once', 'performance', 'On by default. Empty staging sets finish at once', INV],
  LARP_CREATED_RECORD_SKIP: ['Cached pipeline records not recopied', 'performance', 'On by default. Saved pipelines are not recopied', INV],
  LARP_COPYBACK_RETAIN: ['Copyback source kept until sent', 'performance', 'On by default. Readback copies keep their texture until they run', INV],
  LARP_READBACK_UPLOAD_SNAPSHOT: ['Consistent readback uploads', 'performance', 'On by default. Readback bytes and hash are taken under the seqlock', INV],
  LARP_THIN_LIST_RELEASE: ['Idle list cleanup', 'performance', 'On by default. A finished list lets go of its card-copy notes (Vodka)', INV],
  LARP_WAIT_SPIN_US: ['Wait spin', 'performance', 'Off: 50 measured slower', num('µs', { step: 10 })],
  LARP_SL_BUFFERS: ['Streamline buffers', 'frames', '2 to 8 on Streamline presentation paths. The bundled script uses 2.', num('', { min: 2, max: 8, step: 1, unset: 'Auto' })],
  LARP_CORES: ['CPU cores', 'performance', 'Split puts layer workers on another CCD; fast restores core binding.', pick(unset('Auto'), is('Split CCDs', 'split'), is('Fast cores', 'fast'), is('Title masks', 'title'), is('Free', 'free'))],
  LARP_SHADER_FAST: ['Fast shaders', 'frames', 'Off: rebuilds the shader cache, not measured', B],
  LARP_HOST_FLOAT: ['Host float math', 'frames', 'Off: rebuilds the shader cache, not measured', B],
  LARP_SUBMIT_AHEAD: ['Submit ahead', 'performance', 'Send GPU work from a separate thread. Can make pacing less even.', INV],
  LARP_VODKA_VBIB_DEDUP: ['Skip repeat buffers', 'performance', 'Avoid setting the same vertex or index buffer twice in a row.', INV],
  LARP_VODKA_MIPS_WAVE: ['Batched mip uploads', 'performance', 'Group compatible texture uploads to reduce repeated GPU barriers.', INV],
  LARP_VODKA_SCRATCH_WORDS: ['Smaller scratch', 'performance', 'Use less padding between temporary GPU data blocks.', INV],
  LARP_BARRIER_MERGE: ['Merged barriers', 'performance', 'Combine compatible GPU barriers and skip redundant waits.', INV],
  LARP_CPU_WAVE1: ['Vodka CPU wave 1', 'performance', 'On by default. From Vodka', INV],
  LARP_REPLAY_DIRTY_FAST: ['Fast replay dirty setters', 'performance', 'On by default. Dirty replay setters skip the full thunk (Vodka)', INV],
  LARP_DESC_SPIN_YIELD: ['Quick descriptor read give-up', 'performance', 'On by default. Descriptor reads yield at 64 spins, sleep after 128 (Vodka)', INV],
  LARP_FG_RESUME: ['Frame gen comes back', 'frames', 'On by default. After map, pause or a skipped cutscene', INV],
  LARP_FG_OFF_HOLD: ['Frame gen re-enable delay', 'frames', 'On by default. DLSS-G waits a few presents before going on again', INV],
  LARP_FG_OFF_CLEANUP: ['Release finished frame-gen inputs', 'frames', 'On by default. Unneeded frame-gen copies are let go after switch-off', INV],
  LARP_SL_39_BACKOFF: ['Wait out a memory refusal', 'frames', 'On by default. A result-39 refusal is re-asked at most once a second', INV],
  LARP_SL_RESUME_RESET: ['Frame gen resume reset', 'frames', 'On by default. Long gaps and refused switch-ons reset DLSS-G continuity', INV],
  LARP_SL_RESIZE_RESET: ['Frame gen resize reset', 'frames', 'On by default. Resizes refresh Streamline sizes and clear stale frame-gen state', INV],
  LARP_SL_SETOPTIONS_STRICT: ['Defer resize until FG releases', 'frames', 'On by default. A refused switch-off defers the resize a present', INV],
  LARP_SL_REARM_RELEASE: ['Frame gen rearm release', 'frames', 'Off by default. A stuck generator releases its resources off and on', B],
  LARP_NGX_PACING: ['Direct NGX pacing', 'frames', 'Space frames after GPU completion. Choose NGX and a multiplier before launch', INV],
  LARP_FG_REPORT: ['Streamline sample counts', 'frames', 'Log single-frame samples and game focus at each Streamline report', INV],
  LARP_FPS_MONITOR: ['FPS monitor', 'frames', 'Show the F9 monitor and record local frame times in the play log', INV],
  LARP_F9_GUIDE: ['F9 pacing and shortcuts', 'frames', 'Shift+F9 hides or restores the panel. Ctrl+F9 clears the graph and lows.', INV],
  LARP_WARM: ['Startup pipelines', 'performance', 'Auto uses your play history. Try All if new places stutter.', pick(unset('Auto'), is('All', 'all'), is('Used only', 'used'), is('Skip', '0'))],
  LARP_PANEL_CORNER: ['F9 position', 'frames', 'Pick a corner or drag the panel in FPS monitor. 50x50 centers it.', pick(unset('Top left'), is('Top right', 'top-right'), is('Bottom left', 'bottom-left'), is('Bottom right', 'bottom-right'), is('Center', '50x50'))],
  LARP_PANEL_COLOR: ['F9 tint', 'frames', 'Change the background of the compact strip and monitor.', pick(unset('Black'), is('Graphite', 'graphite'), is('Midnight', 'midnight'), is('Navy', 'navy'), is('Petrol', 'petrol'), is('Forest', 'forest'), is('Brown', 'brown'), is('Wine', 'wine'), is('Plum', 'plum'), is('Violet', 'violet'))],
  LARP_PANEL_SCALE: ['F9 size', 'frames', 'Scale the compact strip and monitor. Very small screens can limit the size.', num('%', { min: 50, max: 200, step: 1, unset: '100' })],
  LARP_PANEL_OPACITY: ['F9 shade', 'frames', 'Set the background strength. The monitor uses a darker shade than Compact.', num('%', { min: 0, max: 100, step: 1, unset: '50' })],
  LARP_PANEL_SMALL_DETAIL: ['Compact frame times', 'frames', 'Include frame time and 1% low on the compact strip.', INV],
  LARP_PANEL_ROWS: ['F9 monitor layout', 'frames', 'Hide the hardware gauges or keep only the rates and timing footer.', pick(unset('Full'), is('Graph', 'graph'), is('Rates', 'rates'))],
  LARP_PERF_OVERLAY: ['F9 starting view', 'frames', 'Cycle in game with F9 or hold both sticks. Monitor needs FPS monitor on', pick(unset('As saved'), is('Off', '0'), is('Compact', 'mini'), is('Monitor', 'monitor'), is('Details', 'medium'))],
  LARP_SL_MIDFRAME_WAIT_BOUND: ['Bound the frame-gen wait', 'frames', 'On by default. A never-signalling generated picture ends its wait', INV],
  LARP_MVFG_RETIRE: ['MVFG history retire', 'frames', 'On by default. Retires replaced MVFG history with its list (larpcity PR 6863)', INV],
  LARP_AUDIO_MMCSS: ['Audio priority', 'audio', 'On by default. Game audio gets pro audio priority', INV],
  // ab-1227 (12-11): on in the build, the "0" line turns them off
  LARP_RT_BUILD_BARRIERS: ['RT build barriers', 'performance', 'Off: tested with merged barriers', INV],
  LARP_VODKA_HOSTED_LOCKFREE: ['Lock-free hosted memory', 'performance', 'Off: no gain as a group (Vodka waves 5 to 8)', INV],
  LARP_VODKA_STAGE_QUICK: ['Quick staging', 'performance', 'Off: no gain as a group (Vodka waves 5 to 8)', INV],
  LARP_VODKA_ARENA_CACHE: ['Arena cache', 'performance', 'Off: no gain as a group (Vodka waves 5 to 8)', INV],
  LARP_VODKA_VAS_SKIP: ['Address space skip', 'performance', 'Off: no gain as a group (Vodka waves 5 to 8)', INV],
  LARP_VODKA_BYTE_VIEWS: ['Byte views', 'performance', 'Off: no gain as a group (Vodka waves 5 to 8)', INV],
  LARP_VODKA_AVX2_COPY: ['AVX2 copies', 'performance', 'Off: no gain as a group (Vodka waves 5 to 8)', INV],
  LARP_SAFECOPY_NT: ['Streaming copies for big uploads', 'performance', 'Big copies stream past the CPU cache. Needs AVX2 copies on. 0 = plain', INV],
  LARP_WATCH_LOCKFREE: ['Lock-free memory reads', 'performance', 'On by default. Reads skip the spans lock. 0 = old locked path', INV],
  LARP_VODKA_MIPS_TRIM_ONCE: ['Mip trim once', 'performance', 'Off: no gain as a group (Vodka waves 5 to 8)', INV],
  LARP_VODKA_SKIP_USED_BY: ['Skip used-by', 'performance', 'Off: no gain as a group (Vodka waves 5 to 8)', INV],
  // ab-1227 kit 2: on in the build, a "0" line turns them off
  LARP_CARD_WAIT_BOUNDED: ['GPU loss message', 'performance', 'A lost GPU ends the game with a message, no hang', INV],
  LARP_BARRIER_HOLD: ['Freed texture crash fix', 'performance', 'Fixes a crash when a texture is freed too early', INV],
  // deep-dive-13: on in the build (larpcity PR #6862), a "0" line turns it off
  LARP_RESOLVE_VALIDATE: ['Checked texture resolves', 'performance', 'A resolve that does not fit is skipped instead of sent to the card', INV],
  LARP_FINALS_FAST: ['Cheaper memory upkeep', 'performance', 'Cheaper per-frame memory bookkeeping', INV],
  LARP_RT_COUNTS_VRAM: ['RT counters on the card', 'performance', 'Ray tracing counters live in video memory', INV],
  LARP_COMMIT_GUARD_RESUME: ['Pipeline cache comes back', 'performance', 'Caching resumes after a low memory moment', INV],
  LARP_COMMIT_LOAD_FAST: ['Fast world-load start', 'performance', 'No long black screen while the world loads', INV],
  LARP_SL_PICTURE_EXTENT: ['Frame gen skips black bars', 'frames', 'Frame gen ignores black bars', INV],
  LARP_INDIRECT_SPLIT4: ['Indirect light tiles fix', 'picture', 'Fixes stale lighting tiles above 1440p render', INV],
  LARP_COMPACT_EXPORTS: ['Mirror makeup fix', 'picture', 'Fixes dark glossy faces in mirrors. Rebuilds the shader cache', INV],
  LARP_BOUNDED_SCALAR_READS: ['Makeup blur fix', 'picture', 'Fixes makeup blur. Needs the local hash list', INV],
  LARP_ROUNDED_POINT_SAMPLES: ['Soft shadow squares fix', 'picture', 'Fixes dark squares in sun shadows. Needs the hash list', INV],
  LARP_IDLE_LDS_LOCAL: ['Water glitch fix', 'picture', 'Fixes water culling glitches. Needs the hash list', INV],
  LARP_STACKS_SAFE: ['Safe crash dumper', 'diagnostics', 'The crash dumper cannot crash itself', INV],
  LARP_DS_FULL_PRESS: ['Full trigger at 95%', 'input', 'DualSense triggers read full at 95% press', INV],
  LARP_MENU_TAB_SOLID: ['Solid F10 tab', 'game', 'The selected F10 tab is painted solid', INV],
  LARP_F10_STICK_RELEASE: ['F10 stick fix', 'input', 'Closing F10 with a stick held keeps your input', INV],
  LARP_MENU_KEEP_SCROLL: ['Steady F10 list', 'game', 'The F10 list stops jumping when you move up', INV],
  LARP_CAP_LIVE: ['Live FPS cap', 'frames', 'An FPS cap changed in F10 applies at once', INV],
  LARP_FOLDER_UNQUOTE: ['Quoted folders work', 'diagnostics', 'Folder settings with quotes work', INV],
  LARP_ZIPLOGS_CONTROLS: ['Controls in log ZIP', 'diagnostics', 'F6 log ZIP includes the controls file', INV],
  LARP_AGILITY_SCAN: ['D3D12 start fix', 'performance', 'Fixes D3D12 refusing to start', INV],
  LARP_LOG_WARN: ['Log setting warning', 'diagnostics', 'Warns about a bad log setting', INV],
  LARP_DSTORAGE_WORKERS_CHECK: ['DirectStorage hang fix', 'performance', 'No hang when DirectStorage workers fail', INV],
  LARP_DSTORAGE_PRESSURE_RETRY: ['Out-of-memory read retry', 'performance', 'A streaming read short on resources frees queued decodes and retries once', INV],
  LARP_DSTORAGE_GROUP_WRITES: ['Grouped texture cache writes', 'performance', 'Small streamed textures cache in fewer, larger writes. 0 = one by one', INV],
  LARP_ZLIB_OVERFLOW_PROVE: ['Oversized stream diagnosis', 'diagnostics', 'Oversized streams are proved before they are reported; off = old message', INV],
  LARP_DSTORAGE_CLOSE_RELEASE: ['Free closed-file cache blocks sooner', 'performance', 'Queued decoded blocks of a closed file are freed at once', INV],
  LARP_MAP_DRAG_WIDE: ['Map drag fix', 'input', 'Fixes a map drag overflow', INV],
  LARP_MAP_DRAG_RELEASE: ['Map drag release fix', 'input', 'A map drag let go outside the window stops instead of sticking', INV],
  LARP_RAM_GUARD: ['Pause shaders on low RAM', 'performance', 'Shader builds pause under 2 GB free RAM', INV],
  LARP_BULK_16G: ['Pipeline workers on 16 GiB PCs', 'performance', 'Shader builds keep more workers on 16 GiB PCs when memory is low', INV],
  LARP_WATCHDOG_FEED_IDLE: ['Watchdog fed during stalls', 'performance', 'Watchdog fed while no frame begins, so a long hitch is ridden out', INV],
  LARP_LIVE_STATE_REUSE: ['Reused pipeline states', 'performance', 'Identical pipeline states are shared while pipelines are created live', INV],
  LARP_PENDING_PIPELINE_BOX: ['Compact pending pipelines', 'performance', 'Pending pipeline records stay small until a pipeline is kept', INV],
  LARP_DSTORAGE_NORMAL: ['Normal streaming priority', 'performance', 'Texture streaming at normal priority', INV],
  LARP_SYSTEM_SHADER_CACHE: ['Keep the Windows shader copy', 'performance', 'Ask Windows to keep a second copy of compiled shaders.', B],
  LARP_ALIAS_OVERLAP_LIMIT: ['Water edge outline fix', 'picture', 'Fixes coloured outlines at water edges', INV],
  LARP_WARM_MANIFEST: ['Faster warm starts', 'performance', 'Warm starts skip pipelines already built', INV],
  LARP_RESOURCE_DESC1: ['Resource info read fix', 'performance', 'Fixes a too-long read in resource info', INV],
  LARP_HIDE_PIPELINE_BANNER: ['Hide the shader banner', 'game', 'Hides the pipeline compile banner. Off by default', B],
  LARP_BY_HASH_DIR: ['Shader fix lists', 'diagnostics', 'Folder with the local fix lists for three shader fixes', { kind: 'text' }],
  // ab-1228 kit 3: on in the build, a "0" line turns them off
  LARP_BVH_GUARD: ['RT setup guard', 'performance', 'Ray tracing setup cannot call a missing function', INV],
  LARP_BVH_INDEX_GUARD: ['BVH index count guard', 'performance', 'On by default. No index buffer means zero indices, not a null read', INV],
  LARP_RT_DECODE_BOUNDS: ['RT decode bounds', 'performance', 'Ray tracing index decode stays in its buffer', INV],
  LARP_RT_UPDATE_REVALIDATE: ['Ray tracing update check', 'performance', 'Ray tracing updates rechecked before writing', INV],
  LARP_RT_TABLE_RELEASE: ['Stale RT tables released', 'performance', 'Old ray tracing tables let go between builds', INV],
  LARP_RT_SKIP_SMALL_RUNS: ['RT free-range skip', 'performance', 'Allocations skip too-small gaps; off = old scan', INV],
  LARP_ALIAS_REVALIDATE: ['Stale texture view fix', 'picture', 'Rebuilds stale texture view plans', INV],
  LARP_HEAP_RETRY: ['Memory comes back', 'performance', 'After a low memory moment, heaps return a second later', INV],
  LARP_CRASH_PAGE_SAFE: ['AMD step page guard', 'performance', 'The AMD instruction handler cannot read past a page', INV],
  LARP_MIPS_UNLOCKED_READ: ['Unlocked texture reads', 'performance', 'Texture reads skip a global lock while copying', INV],
  LARP_SUBRENDER_TLS_CACHE: ['Per-thread draw cache', 'performance', 'A lock-free cache on each recording thread', INV],
  LARP_SUBRENDER_STRICT: ['Strict recording-thread install', 'performance', 'Sizes patch before copy hooks; a partial install stops startup', INV],
  LARP_FILL_BATCH: ['Fewer locks per list', 'performance', 'Fewer locks when a command list closes', INV],
  LARP_WARM_MANIFEST_INPUTS: ['Warm start keeps input changes', 'performance', 'Warm starts survive input setting changes', INV],
  LARP_THICK_SLABS: ['Volume texture layout', 'picture', 'Correct layout for clouds and fog volumes', INV],
  LARP_INT16_INLINE_F32: ['Shader fix: 16-bit constants', 'frames', 'Translator fix. Rebuilds the shader cache once', INV],
  LARP_READFIRSTLANE_ONE_SELECT: ['Shader fix: empty lanes', 'frames', 'Translator fix. Rebuilds the shader cache once', INV],
  LARP_LANE_UNIFORM_IMPLICIT: ['Shader fix: lane analysis', 'frames', 'Translator fix. Rebuilds the shader cache once', INV],
  LARP_DPP_ROW_MASK_CONSOLE: ['Shader fix: row mask', 'frames', 'Translator fix. Rebuilds the shader cache once', INV],
  LARP_DECODE_FIXES: ['Shader fix: decode', 'frames', 'Translator fix. Rebuilds the shader cache once', INV],
  LARP_INLINE_F64_BITS: ['Shader fix: 64-bit constants', 'frames', 'Translator fix. Rebuilds the shader cache once', INV],
  LARP_PAIRS_FIXES: ['Shader fix: lane pairs', 'frames', 'Translator fix. Rebuilds the shader cache once', INV],
  LARP_LANE_PAIRS_NVIDIA: ['Tiled shadow fix', 'picture', 'Fixes tiled shadows on NVIDIA. Needs the hash list', INV],
  LARP_WIDEN_BARRIER_REFUSE: ['GPU hang guard', 'frames', 'Avoids a GPU hang pattern around barriers', INV],
  LARP_OPT_CANON_CMP: ['Merged comparisons', 'frames', 'The optimizer merges equal comparisons', INV],
  LARP_SAVE_COPY_SPACE: ['Save space check', 'game', 'Saves check free space first', INV],
  LARP_SAVE_BLOB_SIZE: ['Save size check', 'game', 'Refuses absurd save sizes', INV],
  LARP_XGAMESAVE_READ_LENGTH: ['Save read length check', 'game', 'Rejects a save blob that changes length mid-read', INV],
  LARP_STORAGE_USAGE_ERR: ['Honest storage errors', 'game', 'Storage query fails honestly', INV],
  LARP_STORAGE_PROMPT_WRITABLE: ['Real free space', 'game', 'Storage grant matches real free disk', INV],
  LARP_MANIFEST_SIZE_SAT: ['Quota fix', 'game', 'No tiny quota from a huge number', INV],
  LARP_XMEM_MAP_OVERFLOW: ['Memory map guard', 'performance', 'Crash hardening for memory maps', INV],
  LARP_XMEM_LATE_COMMIT: ['Late memory commit', 'performance', 'Committing part of a reserved range later works instead of failing', INV],
  LARP_WINE_XMEM: ['Wine memory regions', 'performance', 'Verify split allocations and preserve adjacent reservations under Wine', INV],
  LARP_ROSETTA_ZERO: ['Rosetta memory clearing', 'performance', 'Translate AMD clearing loops at load time in Wine on a Mac', INV],
  LARP_ROSETTA_CLWB: ['Rosetta cache write-back', 'performance', 'Translate complete cache write-back loops before running under Rosetta', INV],
  LARP_ROSETTA_WIDE: ['Split wide Rosetta writes', 'performance', 'Try two smaller writes if loading stops on a tracked memory page', B],
  LARP_WINE_PCM: ['Stereo for spatial audio', 'audio', 'Mix static spatial objects to stereo if Wine playback cuts out', B],
  LARP_APPLE_RUMBLE: ['Controller vibration', 'input', 'Use supported Apple controller motors during Play through the Mac launcher', B],
  LARP_APPLE_PADS: ['Apple gamepads', 'input', 'Use the Mac launcher for controller input when Wine cannot see a pad', B],
  LARP_ROSETTA_FOCUS: ['Release input on app switch', 'input', 'Clear held controls and rumble while another Mac app is in front', INV],
  LARP_ROSETTA_KEYS: ['Mac keyboard shortcuts', 'input', 'Use left Option plus 2, 9 or 0 as alternatives to F2, F9 or F10', INV],
  LARP_ROSETTA_SCROLL: ['Trackpad scrolling', 'input', 'Accumulate partial wheel notches before pressing a button on Rosetta', INV],
  LARP_APPLE_PRESSURE: ['Respond to memory pressure', 'performance', 'Release idle graphics memory when macOS warns about shared RAM', INV],
  LARP_APPLE_BUDGET: ['Count shared GPU memory', 'performance', 'Use the Mac memory limit even if Wine cannot report a GPU budget', INV],
  LARP_CROSSOVER_BOTTLE: ['CrossOver bottles', 'performance', 'Choose the named bottle when using the CrossOver app on macOS', INV],
  LARP_APPLE_BACKUP: ['Back up before Play on Mac', 'performance', 'Verify a local backup of changed saves before starting Wine', B],
  LARP_APPLE_HOME: ['Shared Mac launcher', 'display', 'Use the common Play screen and appearance controls on macOS', INV],
  LARP_APPLE_PROFILES: ['Mac launch profiles', 'game', 'Save and compare named Mac configurations without moving local files', INV],
  LARP_APPLE_REVIEW: ['Check Mac launch choices', 'game', 'Refresh before launch if another window changed the Mac setup', INV],
  LARP_APPLE_HISTORY: ['Mac session history', 'game', 'Compare recent Play sessions and open the FPS monitor on macOS', INV],
  LARP_WINE_PCM_FOLLOW: ['Follow default output', 'audio', 'Reopen the Wine stereo stream when the default output changes', INV],
  LARP_WINE_SPATIAL_WAIT: ['Wait for spatial audio', 'audio', 'Give the Wine spatial check time to free a full audio packet.', INV],
  LARP_WINE_SPATIAL_RETRY: ['Retry a full spatial buffer', 'audio', 'On Wine, retry one early spatial audio update when the buffer is full', B],
  LARP_WINE_PCM_BUFFER: ['Extra audio buffer', 'audio', 'Hold up to four more packets and refill after gaps in Wine stereo', B],
  LARP_ROSETTA_AVX: ['Verify Rosetta AVX', 'performance', 'Check advertised vector instructions on Apple Silicon without OSXSAVE', INV],
  LARP_CROSSARCH_DETECT: ['Identify the translator', 'performance', 'Keep Rosetta workarounds off when Wine has loaded CrossArch', INV],
  LARP_ROSETTA_STORES: ['Rosetta memory writes', 'performance', 'Use simpler writes on tracked pages to avoid Rosetta stalls', INV],
  LARP_WINE_TLS_UNLOAD: ['Restore Wine thread storage', 'performance', 'Keep new threads working after the loader releases an executable', INV],
  LARP_METAL_MESH_GUARD: ['D3DMetal mesh limit', 'display', 'Prevent a GPU stall when mesh outputs exceed the Metal limit', INV],
  LARP_METAL_MESH_LINK: ['Link mesh outputs', 'display', 'Fit more mesh draws within the D3DMetal limit', INV],
  LARP_METAL_MESH_REPLAY: ['Compute mesh fallback', 'display', 'Run supported meshes through compute when D3DMetal cannot draw them natively', INV],
  LARP_METAL_MESH_WEIGHTS: ['Mesh triangle weights', 'display', 'Supply triangle weights for mesh draws if D3DMetal lacks barycentrics', INV],
  LARP_METAL_TRIANGLE_WEIGHTS: ['Vertex triangle weights', 'display', 'Supply missing pixel barycentrics for D3DMetal vertex draws', INV],
  LARP_METAL_AUTO_RT: ['Automatic ray walks', 'display', 'Run ray walks in software when D3DMetal lacks DXR 1.1', INV],
  LARP_METAL_VIEW_FILLS: ['Protect view heap fills', 'display', 'Keep D3DMetal submissions separate from large descriptor copies', INV],
  LARP_METAL_RGB32: ['Three-channel buffers', 'display', 'Use the original 12-byte RGB32 elements through raw buffer views on D3DMetal.', INV],
  LARP_METAL_QUEUE_RECOVERY: ['Recover stopped queues', 'display', 'Check GPU copies and replace a stopped D3DMetal queue once.', INV],
  LARP_METAL_SHADER_INDEX: ['Read shaders on demand', 'display', 'Keep an index of saved shaders instead of a second full copy on D3DMetal', INV],
  LARP_METAL_PIPELINE_LIBRARY: ['Pipeline libraries', 'display', 'Save D3DMetal graphics and compute pipelines in separate libraries', B],
  LARP_METAL_SPLIT_UNKNOWN: ['Split wide tile passes', 'display', 'Split indirect tile work when its width is unknown on D3DMetal', INV],
  LARP_METAL_TILES: ['Sparse geometry', 'display', 'Check and map streamed geometry in 64 KiB tiles on D3DMetal', B],
  LARP_METAL_LOCK_RECOVERY: ['Recover abandoned image locks', 'display', 'Clear locks left behind by interrupted image updates once both queues are idle', INV],
  LARP_METAL_VOLUME_READS: ['Separate 3D texture reads', 'display', 'Start a new GPU submission when reading a 3D texture after a compute write', INV],
  LARP_METAL_UAV_SIZE: ['Writable texture sizes', 'display', 'Query the selected mip on D3DMetal using a separate shader cache', INV],
  LARP_METAL_SAMPLE_OFFSETS: ['Texture sample offsets', 'display', 'Translate extra texel offsets on D3DMetal using a separate shader cache', INV],
  LARP_METAL_GRADIENTS: ['Texture gradient precision', 'display', 'Read explicit texture gradients independently of coordinate precision', INV],
  LARP_METAL_GATHER: ['Exact gather positions', 'display', 'Use the exact hardware texel footprint for gathers at a level on D3DMetal', INV],
  LARP_METAL_PRESENT_MAX: ['Presentation limit', 'display', 'Limit the final image on D3DMetal. Lower sizes can soften text.', pick(unset('Off'), is('720p', '720'), is('1080p', '1080'), is('1440p', '1440'))],
  LARP_METAL_LIGHT_COPY: ['Copy packed lighting', 'display', 'Use a separate texture for packed light reads on D3DMetal', B],
  LARP_METAL_ATOMIC_LOCKS: ['64-bit image updates', 'display', 'Use 32-bit locks for 64-bit image updates on D3DMetal', INV],
  LARP_METAL_LOCK_BALLOT: ['Check all waiting lanes', 'display', 'Count every active GPU lane before retrying a locked image update', INV],
  LARP_METAL_ATOMIC_UMAX: ['Combine image maxima', 'display', 'Group updates to the same pixel before taking a D3DMetal image lock', B],
  LARP_WINE_HLSL: ['Wine shader helpers', 'display', 'Use compatible screen, compute and ray preparation shaders on Wine', INV],
  LARP_DRIVER_CACHE_TRIM: ['NVIDIA cache trim interval', 'performance', 'Seconds between checks. Automatic uses 60 on Windows and 0 under Wine', num('s', { min: 0, step: 1, unset: 'Auto' })],
  LARP_DSTORAGE_READ_RANGE: ['Bad read guard', 'performance', 'A bad streaming read fails fast', INV],
  LARP_DSTORAGE_STAGING_CLAMP: ['Staging size clamp', 'performance', 'A bad staging size setting clamps', INV],
  LARP_BUFFER_EXTENT: ['Buffer size guard', 'performance', 'Overflowing buffer sizes refused', INV],
  // ab-1214 kit 8: on in the build, the daily script's "0" line turns them off after its a/b
  LARP_KEEP_WORLD_LOAD: ['Keep world loading', 'performance', 'Off in the script: no FPS gain, one start hung', INV],
  LARP_TIMER_RES: ['Fine timer resolution', 'performance', 'Off in the script: no FPS gain in tests', INV],
  LARP_IMAGE_TMP_UNIQUE: ['Safe game image cache', 'game', 'Two launches cannot corrupt the cached image', INV],
  LARP_MOUSE_PACKET_ATOMIC: ['Smoother diagonal mouse', 'input', 'Diagonal mouse moves stay in one frame', INV],
  LARP_PS_SLOT_KEEP: ['DualSense keeps its slot', 'input', 'Keeps the slot and rumble when another pad drops', INV],
  LARP_XG_TILING_NULL: ['Tiling query guard', 'performance', 'Crash hardening for a tiling query', INV],
  // kit 7b: opt-in legacy overlay (off by default); native Settings tab stays on
  LARP_MENU: ['Legacy F10 overlay', 'game', 'Off by default. Use the native in-game Settings tab instead.', B],
  LARP_MENU_COAST: ['High-contrast F10', 'game', 'Larger labels and a marker on the active value (legacy F10 overlay).', INV],
  LARP_MENU_KEYS: ['F10 reset and pad prompts', 'input', 'Backspace, X or Square resets a row in the legacy F10 overlay.', INV],
  LARP_MENU_PAD: ['View + Menu (legacy F10)', 'input', 'Open the legacy F10 overlay on a pad. The game may see the first press.', B],
  LARP_PERF_PAD: ['L3 + R3 for performance', 'input', 'Hold both sticks for one second. The game also sees both presses.', INV],
  LARP_PAD_LOST_NOTICE: ['Controller disconnect notice', 'input', 'Show a notice if the active controller disconnects. Play continues.', INV],
  LARP_OVERLAY_DIRECT: ['Lighter overlay updates', 'performance', 'Skip redundant pixel copies and scaling work when redrawing F9 or F10.', INV],
  LARP_OVERLAY_FIT: ['Fit F9 and F10 to the window', 'display', 'Keep text and mouse clicks aligned when a display changes shape.', INV],
  LARP_PROXY_REPORT: ['Game libraries in PC setup', 'game', 'List common mod library names that remain in place during solo play.', INV],
  LARP_F10_SETTLE: ['Apply the last F10 choice', 'game', 'Save every step. Reset the picture once you stop adjusting or close F10.', INV],
  LARP_MAP_KEYS: ['Keyboard map navigation', 'input', 'Press a direction key after using the map cursor to regain keyboard control.', INV],
  LARP_PANEL_SECONDS: ['F9 graph history', 'frames', 'Plot rendered frame times over a fixed interval. Amber marks slow peaks.', pick(unset('120 frames'), is('6 seconds', '6'), is('12 seconds', '12'), is('30 seconds', '30'))],
  LARP_ALIAS_SYNC: ['Wait for alias pool work', 'picture', 'On by default. Shared alias textures wait for earlier work.', INV],
  LARP_FG_RESET_KEPT: ['Show the game picture at resets', 'frames', 'On by default. A camera cut shows the game picture, not an old generated one.', INV],
  LARP_PAGER_SMALL_BUDGETS: ['Keep small stream budgets', 'performance', 'On by default on a lowered pool. Keep small map and interface budgets.', INV],
  LARP_MVFG_GRID_SCALE: ['MVFG scale change motion', 'frames', 'On by default. Match history motion to the render grid after a scale change.', INV],
  LARP_DEFER_UPSCALER_RESET: ['Defer upscaler changes', 'game', 'Off by default. Save upscaler and render-scale changes for the next start.', B],
  LARP_ALIAS_LET_GO: ['Release old alias pool memory', 'performance', 'On by default. Free an old alias pool layout about a second after a reset.', INV],
  LARP_DESC_READ_YIELD: ['Yield descriptor readers', 'performance', 'On by default. Yield more while a descriptor record read is contested.', INV],
  LARP_REFLEX_FIRST_FLIP: ['End Reflex simulation on flip', 'frames', 'On by default. End the Reflex simulation at the first heap flip.', INV],
  LARP_XMEM_STALE_RESERVATIONS: ['Prune stale XMem reservations', 'performance', 'On by default. Prune stale XMem reservations on reuse and release.', INV],
  LARP_D16_BIAS: ['16-bit depth shadow bias', 'picture', 'On by default. Scale 16-bit depth bias x256 on 24-bit host depth.', INV],
  LARP_BARRIER_COMPUTE_WRITES: ['Count compute writes as written', 'performance', 'On by default. Treat compute queue write layouts as written for ordering.', INV],
  LARP_REFLEX_SLEEP_GUARD: ['Stop Reflex sleeps that hang', 'frames', 'On by default. Skip pre-tick sleeps after five 250 ms+ driver sleeps in a row.', INV],
  LARP_RT_SHORT_SCRATCH: ['Fallback for short RT scratch', 'performance', 'On by default. Build with layer scratch when the title gave too little.', INV],
  LARP_F10_ORDER: ['F10 settings editor', 'game', 'Review saved F10 choices on Play and respect the last setting in each file.', INV],
  LARP_DS_RELEASE_RETRY: ['Retry DualSense release', 'input', 'Try once more after a missed DualSense trigger reset.', INV],
  LARP_WINDOW_REPORT: ['Window size in reports', 'frames', 'Include output and window sizes in session reports. Needs the FPS monitor.', INV],
  LARP_PANEL_SENSORS: ['F9 GPU sensors', 'frames', 'Show temperature, power or both on a supported NVIDIA GPU.', pick(unset('Off'), is('Temperature','temp'), is('Power','power'), is('Both','1'))],
  LARP_PANEL_PACING: ['F9 frame intervals', 'frames', 'Show rendered frame intervals or direct submission gaps on the F9 monitor.', B],
  LARP_MENU_SHORTCUT: ['Quick settings key', 'input', 'Move settings to F6 to free F10 for VISE Mods Hub.', pick(unset('F10'), is('F6','f6'), is('Legacy F10','legacy'))],
  LARP_SHORT_SPIN: ['Yield at frame start', 'performance', 'Yield for the last 250 µs when a frame wait margin is set.', INV],
  LARP_DS_NOTCH: ['DualSense throttle notch', 'input', 'Feel a bump near 70% of R2 travel while driving.', B],
  LARP_SAMPLER_FILL: ['Texture filtering fallback', 'performance', 'Keep linear fallbacks for extra samplers and trim temporary storage.', INV],
  LARP_WHEEL_RELEASE: ['Separate scroll steps', 'input', 'Keep fast scroll steps distinct after a late input check.', INV],
  LARP_PAD_POLL_MS: ['Active controller polling', 'input', 'Check active controllers more often. Shorter intervals use more CPU.', pick(unset('Standard · 8 ms'), is('Quick · 4 ms','4'), is('Fast · 2 ms','2'))],
  LARP_WARM_SESSION: ['Keep warm starts across sessions', 'performance', 'Keep the pipeline index across sound, input, pacing and buffer count changes.', INV],
  LARP_SETTINGS_REREAD: ['Keep game screen changes', 'game', 'Settings changed in the game screen are not overwritten', INV],
  LARP_VISE: ['Plugin host (VISE)', 'game', 'Loads VISE from bin\\vise when its files are there', INV],
  LARP_VISE_WAIT_ATTACH: ['Wait for VISE to attach', 'game', 'Holds the title start until VISE has finished attaching (15 s max)', INV],
  LARP_VISE_STATUS_DEFAULT: ['Hide the VISE diagnostic box', 'game', 'No VISE status box or stuck cursor at startup (Insert still opens its menu)', INV],
  LARP_NS_XML: ['Causeway settings tab', 'game', 'A Causeway tab in the game settings screen', INV],
  LARP_NS_LIVE: ['Live pause menu actions', 'game', 'Use mouse speeds and quick actions saved in NativeSettings while playing.', INV],
  LARP_DS_HID_RETRY: ['DualSense resend', 'input', 'Resends a missed rumble stop or trigger release', INV],
  LARP_DS_PLAYER_LED: ['DualSense player light', 'input', 'Lights the centre player light while connected', INV],

  // kits 4 to 7b: on in the build, a "0" line turns them off (the last six take a value)
  LARP_DSTORAGE_PANIC_GUARD: ['Streaming hang guard', 'performance', 'A failed streaming request no longer hangs its worker', INV],
  LARP_ALIAS_PAGES_MAX: ['Bigger texture alias pool', 'performance', 'Bigger reserved alias pool, address space only', INV],
  LARP_CONSOLE_SAFE: ['Console write guard', 'diagnostics', 'A console write failure cannot end the game', INV],
  LARP_SCRATCH_MIDDLE: ['Less scratch memory', 'performance', 'Command lists hold less scratch memory', INV],
  LARP_RESIDENT_ASK: ['Faster memory zeroing', 'performance', 'Faster memory zeroing emulation on Intel', INV],
  LARP_CUBE_LEAST_LEVEL: ['Shader fix: cube levels', 'frames', 'Translator correctness fix', INV],
  LARP_ISA_BITWISE_MODS: ['Shader fix: bitwise mods', 'frames', 'Translator correctness fix', INV],
  LARP_CVT_RPI_EXACT: ['Shader fix: exact rounding', 'frames', 'Translator correctness fix', INV],
  LARP_GET_LOD_COORDS: ['Shader fix: LOD coords', 'frames', 'Translator correctness fix', INV],
  LARP_SCALAR_ADD_SCC: ['Shader fix: scalar add', 'frames', 'Translator correctness fix', INV],
  LARP_IMAGE_G16_ADDR: ['Shader fix: image address', 'frames', 'Translator correctness fix', INV],
  LARP_DS_WRAP_DATA: ['Shader fix: wrapped data', 'frames', 'Translator correctness fix', INV],
  LARP_TYPED_HEAP_ATOMICS: ['Shader fix: typed atomics', 'frames', 'Translator correctness fix', INV],
  LARP_INT_MEDIAN_BOUNDS: ['Shader fix: median bounds', 'frames', 'Translator correctness fix', INV],
  LARP_RAY_TMIN_CLAMP: ['Ray query min clamp', 'performance', 'Ray tracing query fix', INV],
  LARP_RAY_EXTENT_BITS: ['Ray query extent bits', 'performance', 'Ray tracing query fix', INV],
  LARP_F16_RNE_FAST: ['Cheaper half-float convert', 'frames', 'Cheaper half-float conversion', INV],
  LARP_FENCE_NO_INIT: ['Fence waits keep GPU asleep', 'performance', 'CPU fence waits do not start the GPU device early', INV],
  LARP_TEX_BLOCK_STREAMING: ['Bigger texture heaps', 'performance', 'Bigger texture streaming heaps on 16 GB cards', INV],
  LARP_TEXHEAP_RETRY: ['Texture failure retry', 'performance', 'On by default. A failed texture allocator make retries later, not for the run', INV],
  LARP_DESCRIPTOR_HEAP_RETRY: ['Descriptor heap failure retry', 'performance', 'Off by default. A failed descriptor heap make retries later; 1 = on', ZERO],
  LARP_UPLOAD_ARENA_SHARED: ['Shared upload buffers', 'performance', 'Texture upload buffers shared and made ahead', INV],
  LARP_PRELOAD_NO_DEPTH: ['Keep shadow pipelines loaded', 'performance', 'Shadow pipelines stay loaded from startup', INV],
  LARP_ALIAS_FLOAT_SPLIT: ['Shoreline fringe fix', 'picture', 'Fixes the blue fringe on shorelines', INV],
  LARP_MIPS_READ_POOL: ['Reuse texture read buffers', 'performance', 'Reuses texture read buffers', INV],
  LARP_TEXTURE_ALLOC_INFO_CACHE: ['Texture size cache', 'performance', 'Caches texture size answers from the driver', INV],
  LARP_ASYNC_RESIDENT: ['Async texture residency', 'performance', 'New textures made resident off the frame. Riskiest here', INV],
  LARP_GPU_DETILE: ['GPU texture detiling', 'picture', 'Big compressed textures detiled on the GPU', INV],
  LARP_ICACHE_FLUSH: ['CPU cache flush after patch', 'performance', 'Flushes the CPU instruction cache after patching code', INV],
  LARP_CRASH_STDERR_SAFE: ['Crash report always logged', 'diagnostics', 'The crash report always reaches the crash log', INV],
  LARP_CRASH_REGS: ['Crash log registers', 'diagnostics', 'Crash log shows bytes and memory near registers', INV],
  LARP_SETTINGS_BOM: ['Settings with BOM read', 'game', 'Settings files saved with a BOM read correctly', INV],
  LARP_WHEEL_KEYS_LB: ['Tab and Q weapon wheel', 'input', 'KB/M: Tab + Q switches the weapon wheel in a car', INV],
  LARP_LEAN_GAMEPLAY_CAM: ['Lean keys in gameplay cam', 'input', 'KB/M: lean keys only in the gameplay camera', INV],
  LARP_PROMPTS_PAD: ['Pad prompts mean Xbox', 'input', 'Pad prompts means stock Xbox prompts', INV],
  LARP_ACHIEVEMENTS: ['Offline achievements', 'game', 'Offline achievement progress kept in achievements.txt', INV],
  LARP_ZIPLOGS_DECODE: ['F6 ZIP has all logs', 'diagnostics', 'The F6 ZIP includes all logs and the build info', INV],
  LARP_VEHICLE_LOG_INFO: ['Vehicle changes logged', 'diagnostics', 'Vehicle seat and camera changes logged at info', INV],
  LARP_LIT_TILES: ['Lighting reaches right edge', 'picture', 'Native or DLAA at 5120x1440 keeps render width at 4096', INV],
  LARP_DSTORAGE_LEN_ONCE: ['Ask file length once', 'performance', 'Streaming asks a file\'s length once, not every read', INV],
  LARP_UPLOAD_EPOCH: ['Upload byte count fix', 'performance', 'Texture upload byte count stays right across a release', INV],
  LARP_PANIC_RECOVER: ['Shader panic recovery', 'performance', 'A crash in shader or pipeline making fails one shader', INV],
  LARP_BLAS_BUFFERS_ONCE: ['Fewer ray array refcounts', 'performance', 'Fewer refcount calls building ray tracing arrays', INV],
  LARP_DOT4_I8: ['Int8 dot shaders', 'frames', 'Translates two int8 dot instructions', INV],
  LARP_WARM_MANIFEST_ALIAS: ['Warm start keeps alias flip', 'performance', 'Flipping the alias share switch keeps the warm manifest', INV],
  LARP_WARM_MANIFEST_LCITY: ['Warm start keeps launcher changes', 'performance', 'Panel, overlay, display and host fast path changes keep the warm manifest', INV],
  LARP_WARM_PROFILES: ['Keep recent pipeline indexes', 'performance', 'Remember up to four builds or settings combinations for faster reuse', INV],
  LARP_RETIRE_GROUPS: ['Group GPU releases', 'performance', 'Check pending objects together when they depend on the same GPU submission', INV],
  LARP_PIPELINE_WORKERS: ['Shader compile threads', 'performance', 'Lower to free CPU time. Preload thread overrides take priority.', pick(
    unset('Auto'), ...[1, 2, 4, 6, 8, 12, 16, 24].map(n => is(String(n), String(n))),
  )],
  LARP_WORLD_LOAD_HIGH_CAP: ['World load cap on big RAM PCs', 'performance', '2048 and 4096 keeps on PCs with 32 GiB or more RAM', INV],
  LARP_WORLD_PIPE_SERIAL: ['World-load pipeline places are safe', 'performance', 'A world-load shader build cannot lose its kept place to a race', INV],
  LARP_CONSOLE_ORDERLY: ['Ctrl+C saves first', 'game', 'Closing the console drains queued saves before the pads release', INV],
  LARP_DIRECT_BITCODE: ['Faster shader writer', 'frames', 'Faster shader writer, identical output', INV],
  LARP_FMA_SPLIT: ['Shadow block fix', 'picture', 'Fixes hard 16x16 shadow blocks on NVIDIA', INV],
  LARP_D3D_BG_IDLE: ['Driver compile at idle', 'performance', 'The driver\'s background shader threads run at idle priority', INV],
  LARP_PERMLANE_LANES: ['Shader fix: permlane', 'frames', 'Translator fix for v_permlane', INV],
  LARP_MENU_FAST_PAINT: ['Faster F10 menu', 'game', 'The F10 menu paints faster', INV],
  LARP_COMPARE_COALESCE: ['Fewer compare dispatches', 'performance', 'Fewer GPU compare dispatches for split buffer writes', INV],
  LARP_LOOP_EXIT: ['Shader loops exit cleanly', 'frames', 'Shader loops exit at their limit on every card', INV],
  LARP_JOIN_EDGES: ['Drop empty shader blocks', 'frames', 'Drops empty blocks from translated shaders', INV],
  LARP_VODKA_SHADERS: ['Read Vodka shaders', 'frames', 'Reads Vodka replacement shader files if any are there', INV],
  LARP_NARROW_INDIRECT: ['Narrower indirect barriers', 'frames', 'Indirect draw barriers stop widening to all compute work', INV],
  LARP_CARDED_FIRST: ['Copy before publish fix', 'performance', 'Crash and race fix, copy listed before published', INV],
  LARP_SPARSE_UNMAP_ORDER: ['Streamed geometry unmap fix', 'performance', 'Race fix for streamed geometry unmaps', INV],
  LARP_BARRIER_RANGE: ['Barrier range fix', 'performance', 'Barrier subresource range fix, no wrap', INV],
  LARP_RECT_PIECE_LIVE: ['Rectangle vertex fix', 'picture', 'Rectangle verts read from a reused stream block fixed', INV],
  LARP_ROOT_CBV_ZEROS: ['Unset constants read zero', 'performance', 'Unset root constant views read zeros, not stale data', INV],
  LARP_ROOT_BIND_VALID: ['Stale constants dropped', 'performance', 'Draws with missing backing stop instead of reading old data', INV],
  LARP_PAGER_EPOCH: ['Memory waits wake once', 'performance', 'A full memory release wakes every waiting size exactly once', INV],
  LARP_VIEW_CUT: ['Cut vertex and index views', 'performance', 'Views cut to real size, empty index view drops the draw', INV],
  LARP_RECORD_PRIORITY: ['Recording threads top priority', 'performance', 'List recording threads at top priority', INV],
  LARP_TARGETED_BARRIERS: ['Buffer scoped barriers', 'frames', 'Copy waits and UAV barriers scoped to their buffers', INV],
  LARP_WINDOW_CLEAR_OF_TAKEN: ['Memory Windows avoid GPU buffers', 'performance', 'Memory Windows clamped clear of GPU-owned buffers', INV],
  LARP_FAST_FP: ['Fast math shaders', 'frames', 'Vodka fast-math flags on shaders', INV],
  LARP_FEED_OUTSIDE_FAST: ['Fast heap feed outside cards', 'performance', 'Heap feed fast path for writes outside card ranges', INV],
  LARP_PIPELINE_WAIT_MS: ['Pipeline wait budget', 'performance', 'How long a frame waits for pipelines. 0 turns the default off', num('ms', { unset: '8' })],
  LARP_DSTORAGE_STAGING_MB: ['Streaming staging size', 'performance', 'Size of the streaming staging buffer. 0 turns the default off', num('MB', { unset: '48' })],
  LARP_XMA_HOLD_MS: ['Audio decode hold', 'audio', 'How long audio decode holds. 0 turns the default off', num('ms', { unset: '120' })],
  LARP_HITCH_MS: ['Long frame log limit', 'diagnostics', 'Logs what a long frame spent its time on. 0 = off', num('ms', { unset: '65' })],
  LARP_CRASH_DUMP: ['Crash dump size', 'diagnostics', 'Small by default. Full = full dump. 0 = none', { kind: 'text', unset: 'Small' }],
  LARP_CRASH_DUMP_OUT_OF_PROCESS: ['Crash dump outside the game', 'diagnostics', 'On by default. A second copy writes the dump; 0 = inside, as before', INV],
  LARP_COMMIT_LIMIT_SURVIVE: ['Survive a full commit limit', 'diagnostics', 'On by default; 0 = old behaviour at the commit limit', INV],
  LARP_HEAP: ['Memory allocator', 'performance', 'Default is mimalloc. System = the OS heap', { kind: 'text', unset: 'mimalloc' }],
  LARP_FRAME_GENERATION: ['Frame multiplier', 'frames', 'Off forces base frames only. In game lets F10 decide.', pick(is('Off', '0'), is('2x', '2'), is('3x', '3'), is('4x', '4'), unset('In game'))],
  LARP_FRAME_GENERATOR: ['Frame generator', 'frames', 'Streamline/DLSS on RTX; FSR/MVFG any card; DLSS FG gives FSR on AMD', pick(is('Streamline', 'streamline'), is('DLSS (NGX)', 'dlss'), is('AMD FSR', 'fsr'), is('MVFG (any card)', 'mvfg'), unset('Auto'))],
  LARP_FRAME_WARP: ['Reflex 2 Frame Warp', 'frames', 'RTX only; your nvngx_latewarp.dll. Warps with Streamline FG (whole frames)', pick(is('On', 'on'), unset('Off'))],
  LARP_FRAME_WARP_WITH_FG: ['Frame Warp with frame generation', 'frames', 'On by default: warp runs with Streamline FG. 0 rolls back to FG off', pick(unset('On'), is('Off', '0'))],
  LARP_FRAME_WARP_FG_FIELD: ['Frame Warp distortion field', 'frames', 'On by default. DLSS-G gets the warped picture plus a rotation field', pick(unset('On'), is('Off', '0'))],
  LARP_FRAME_WARP_FG_ALIGN: ['Frame Warp DLSS-G warped inputs', 'frames', 'On by default. DLSS-G gets the warped camera inputs. 0 = field choice', pick(unset('On'), is('Off', '0'))],
  LARP_FRAME_WARP_ORBIT: ['Frame Warp orbit', 'frames', '0 = rotation only (default). 1 = follow the inferred orbit', num('', { min: 0, max: 1, step: 0.05, unset: '0' })],
  LARP_FRAME_WARP_PITCH: ['Frame Warp stick pitch', 'frames', '0 = no foretold stick up/down turn (default; mouse unaffected)', num('', { min: 0, max: 1, step: 0.05, unset: '0' })],
  LARP_FRAME_WARP_EDGE_PAD: ['Frame Warp mirrored edge margin', 'frames', 'Mirrored margin in px for revealed edges. 96 by default; 0 = none', num('px', { min: 0, max: 256, step: 8, unset: '96' })],
  LARP_FRAME_WARP_PREDICTOR: ['Frame Warp predictor', 'frames', 'Adaptive camera-rate predictor by default. Legacy = exact old predictor', pick(unset('Adaptive (v2)'), is('Legacy', 'legacy'))],
  LARP_FW_UI_PLANE: ['Separate 4K UI plane for Frame Warp', 'frames', 'On by default. At 4K Frame Warp leaves the HUD still; 0 = old single plane', INV],
  LARP_STREAMLINE_DIR: ['Streamline folder', 'frames', 'Where the Streamline files are', PATH],
  LARP_SHADER_REPLACE: ['Shader set', 'frames', 'Which rewritten shaders load. A change recompiles them on the first run', { kind: 'variants' }],
  LARP_DLSS_PATH: ['DLSS folder', 'frames', 'Where the DLSS files are', PATH],
  LARP_FSR_PATH: ['FSR folder', 'frames', 'Where the FSR files are', PATH],

  // input and controller
  LARP_KEYBOARD: ['PC keyboard layout', 'input', 'Direct mouse look with driving, flight and puzzle keys. F2 frees the cursor.', B],
  LARP_MNK_TOLERANT: ['Keep keys on a bad bindings line', 'input', 'On by default. One unreadable bindings.ini line keeps the rest of the layout on', INV],
  LARP_VRAM_PRESSURE: ['Adaptive texture memory pressure', 'performance', 'On by default. Lower streamed texture detail under sustained VRAM pressure', INV],
  LARP_VRAM_TRIM: ['Background VRAM trimmer', 'performance', 'On by default. Trim idle caches and empty heaps before VRAM hits budget.', INV, 'dev'],
  LARP_COMMIT_GIVE_BACK: ['OOM emergency reclaim and retry', 'performance', 'On by default. Reclaim spare pools and retry once after GPU OOM.', INV, 'dev'],
  LARP_CARD_POOL: ['Small device-local buffer pool', 'performance', 'On by default. Pack small UAV buffers into shared 4 MiB heaps.', INV, 'dev'],
  LARP_COPY_SLABS_CARD_MB: ['Card copy-slab cap', 'performance', 'Max MB of VRAM used by card copy slabs (default 1024).', num('MB', { min: 0, max: 4096, step: 64, unset: '' }), 'dev'],
  LARP_UPSCALER_ROOM_MB: ['Frame-gen VRAM headroom', 'performance', 'MB kept under the placement cap for FG (auto 512 MiB under 16 GiB).', num('MB', { min: 0, max: 8192, step: 64, unset: '' }), 'dev'],
  LARP_DLSS_SR_IDLE_RELEASE: ['Release idle DLSS-SR under RR', 'performance', 'On by default on tight cards. Free idle SR VRAM while RR runs.', INV, 'dev'],
  LARP_LOW_MEMORY: ['Low-memory VRAM mode', 'performance', 'Off by default. Force tighter VRAM guards and feature retention.', B, 'dev'],
  LARP_KEPT_FLOOR_MB: ['Over-budget kept mip floor', 'performance', 'Minimum MB of kept mips kept over budget (default 0 evicts all).', num('MB', { min: 0, max: 8192, step: 64, unset: '' }), 'dev'],
  LARP_KEPT_RAM_GATE: ['RAM-gated kept mip cache', 'performance', 'On by default. Scale kept mips down when free RAM or commit is tight.', INV, 'dev'],
  LARP_RT_OWN_COMPACTION: ['Static RT BLAS compaction', 'performance', 'On by default on non-AMD GPUs. Compact static BLAS to save VRAM.', INV, 'dev'],
  LARP_RT_SPARE_SLABS: ['Spare RT slab pool cap', 'performance', 'Max spare ray-tracing slabs kept pooled (0 to 32, default 4).', num('', { min: 0, max: 32, step: 1, unset: '' }), 'dev'],
  LARP_RT_TRANSIENT_POOL: ['Transient RT scratch pool', 'performance', 'On by default. Reuse temporary RT UAV buffers across passes.', INV, 'dev'],
  LARP_MID_TIER_COMPACT: ['Texture heap live compaction', 'performance', 'On by default under 16 GiB. Pack sparse 32 MiB texture heaps.', INV, 'dev'],
  LARP_GATHER_BARRIERS: ['BVH gather barrier mode', 'performance', 'Auto enables extra gather barriers on non-NVIDIA GPUs.', pick(unset('Auto'), is('Auto', 'auto'), is('On', 'on'), is('Off', 'off')), 'dev'],
  LARP_LOAD_VEC: ['DXIL load/store vectorization', 'frames', 'On by default. Align and vectorize raw-buffer loads. Rebuilds shader cache.', INV, 'dev'],
  LARP_PHI_FORWARDERS: ['DXIL PHI-forwarder folding', 'frames', 'On by default. Fold empty PHI forwarders. Rebuilds shader cache.', INV, 'dev'],
  LARP_CBV_REMAT: ['DXIL high-pressure CBV remat', 'frames', 'On by default. Rematerialize CBV loads at high register pressure.', INV, 'dev'],
  LARP_LOCAL_SCHED: ['DXIL local load scheduling', 'frames', 'On by default. Latency-aware intra-block scheduling. Rebuilds shader cache.', INV, 'dev'],
  LARP_FUSE_CBV_ROWS: ['DXIL cbuffer-row fusion', 'frames', 'On by default. Fuse scalar cbuffer rows. Rebuilds shader cache.', INV, 'dev'],
  LARP_BUFFER_RADIX: ['Lock-free buffer radix table', 'performance', 'On by default. 2-level lock-free buffer address lookup.', INV, 'dev'],
  LARP_FED_DIRECT: ['ReBAR direct-slab uploads', 'performance', 'Auto uses 4 MiB GPU_UPLOAD slabs under 16 GiB VRAM.', pick(unset('Auto (<16 GiB)'), is('Auto (<16 GiB)', 'auto'), is('All GPUs', 'all'), is('Off', '0')), 'dev'],
  LARP_REBAR_UPLOADED: ['ReBAR uploaded buffers', 'performance', 'Off by default. Back uploaded buffers directly in GPU_UPLOAD memory.', B, 'dev'],
  LARP_RAM_TRIM: ['Cold shader-cache RAM trimmer', 'performance', 'Off by default. Incrementally unlock cold mapped shader-cache pages.', B, 'dev'],
  LARP_CAS_SHARPEN: ['AMD CAS sharpener default', 'picture', 'On by default. Use AMD FidelityFX CAS when sharpen mode is unset; 0 = NIS.', INV, 'player'],
  LARP_HDR_AUTO: ['Auto-toggle Windows HDR', 'display', 'On by default with HDR. Turn Windows HDR on for the game and restore on exit.', INV, 'player'],
  LARP_DLSS_REACTIVE: ['DLSS SR reactive mask', 'picture', 'Off by default. Bind title reactive masks on DLSS Super Resolution.', pick(unset('Off'), is('Off', 'off'), is('Preset F', '1'), is('Force all', 'force')), 'dev'],
  LARP_TITLE_PRIORITY_MAX: ['Title thread priority cap', 'performance', 'Cap title job threads at Normal on <=12T pools (audio stays time-critical).', pick(unset('Auto (0 on ≤12T)'), is('Normal (0)', '0'), is('Above normal (1)', '1'), is('Off', 'off')), 'dev'],
  LARP_PSO_FIRST_BIND_LOCK: ['PSO first-bind lock', 'performance', 'On by default. Serialize first SetPipelineState of each host PSO.', INV, 'dev'],
  LARP_GPU_COUNTERS: ['GPU VRAM counter warnings', 'diagnostics', 'Poll Windows GPU counters every 10 s; warn if apps use >=300 MiB VRAM.', B, 'dev'],
  LARP_DS_BT_BUFFER_MS: ['DualSense BT haptics buffer', 'input', 'Wireless DualSense Bluetooth haptics buffer in ms (8-255; default 64).', num('ms', { min: 8, max: 255, step: 4, slider: true, unset: '64' }), 'dev'],
  LARP_DS_BT_MIN_RATE: ['DualSense BT min report rate', 'input', 'Min BT report rate (Hz) before pausing BT haptics; 0 = off.', num('Hz', { min: 0, max: 1000, step: 10, unset: '100' }), 'dev'],
  LARP_DS_RUMBLE_SYNTH: ['DualSense ducked rumble synth', 'input', 'Ducked USB/BT rumble synthesis so motors do not mute audio haptics.', B, 'dev'],
  LARP_DS_LOW_BATTERY_PULSE: ['DualSense low-battery pulse', 'input', 'Gentle low-battery lightbar pulse when wireless DualSense <= 15%.', INV, 'dev'],
  LARP_DS_IDLE_MINUTES: ['DualSense BT idle power-off', 'input', 'Auto-power-off idle BT DualSense after N min, ignoring gyro (0 = off).', num('min', { min: 0, max: 240, step: 5, unset: '0' }), 'dev'],
  LARP_PRELUDE_COPIES: ['Inline prelude buffer copies', 'performance', 'Record small plain buffer drains inline on the graphics submission.', B, 'dev'],
  LARP_GLOBAL_TABLE_STRIPES: ['Striped global table lock', 'performance', 'Use 64-stripe per-block lock on the global descriptor table.', B, 'dev'],
  LARP_LIVE_MOUSE: ['Live mouse speed', 'input', 'Adjust look and aim in F10 or the pause menu. 100% keeps your profile.', INV],
  LARP_GYRO_AIM: ['Gyro aim', 'input', 'Hold L2 or LT on foot to fine-tune aim with a motion pad. Requires SDL3.', pick(unset('Off'), is('Gentle', 'gentle'), is('Normal', 'normal'), is('Quick', 'quick'))],
  LARP_BUILTIN_BINDINGS: ['Built-in PC bindings', 'input', 'Use direct look with Mouse + keys. Turn off for standard controls.ini.', INV],
  LARP_CONTROLS: ['Mouse capture', 'input', 'Auto follows input. Pad first leaves the pointer free.', pick(unset('Auto'), is('Mouse', 'mnk'), is('Pad first', 'pad'))],
  LARP_IDLE_KEY_POLL: ['Idle key polling', 'input', 'Skips the keyboard scan while no key or mouse input arrived. 0 = scan every poll', INV],
  LARP_PROMPTS: ['Button prompts', 'input', 'Live follows the device used last. Auto picks once at start', pick(is('Live', 'live'), is('Auto', 'auto'), is('PlayStation', 'playstation'), is('Xbox', 'xbox'))],
  LARP_DS_TRIGGERS: ['DualSense triggers', 'input', "The game's adaptive trigger effects", B],
  LARP_DS_TRIGGER_STRENGTH: ['Trigger strength', 'input', '100 = as the game asks', num('%', { min: 10, max: 100, step: 5, slider: true, unset: '100' })],
  LARP_DS_HAPTICS: ['DualSense haptics', 'input', 'Audio haptics on the actuators', B],
  LARP_DS_BT_HAPTICS: ['DualSense Bluetooth haptics', 'input', 'Wireless fallback. Enable DualSense haptics and rumble, then restart the game.', INV],
  LARP_PAD_MIXER_GUARD: ['Controller audio guard', 'input', 'Skip idle pad audio and keep the game mixer from waiting for a controller', INV],
  LARP_PAD_HAPTICS_REARM: ['Pad haptics rearm', 'input', 'Reconnecting the pad restarts haptics capture; stale frames are dropped', INV],
  LARP_DS_HAPTICS_FLAGS: ['DualSense audio haptics flags', 'input', 'On by default. Rumble flags only while motors run, so haptics stay on', INV],
  LARP_DS_TOUCHPAD: ['DualSense touchpad', 'input', 'Map = pan and pinch on the map. Swipes = also the d-pad. Split = also menu', pick(unset('Click opens the map'), is('Off', '0'), is('Map', 'map'), is('Map and swipes', 'on'), is('Split', 'split'))],
  LARP_DS_TRIGGER_RUMBLE: ['Trigger rumble', 'input', 'Wall = a firm trigger wall instead of vibration. Also an F10 row', pick(unset('Vibration'), is('Wall', 'wall'))],
  LARP_RUMBLE: ['Pad motors', 'input', 'Also an F10 row', pick(unset('On'), is('Off', 'off'))],
  LARP_DS_PLAYER_INDEX: ['DualSense player lights', 'input', 'The player LEDs show the slot', INV],
  LARP_PAD_HIDES_CURSOR: ['Pad hides the cursor', 'input', 'Moving the mouse shows it again', B],
  LARP_PAD_DEADZONE: ['Pad dead zone', 'input', '0 off, 1 XInput, up to 0.90 manual. Right stick min 26.5%, triggers 11.8%.', num('', { min: 0, max: 1, step: 0.05 })],
  LARP_PAD_WAKE: ['Resting pad stays quiet', 'input', 'A resting pad no longer steals control from keyboard and mouse', B],
  LARP_KBM_RETURN: ['Keyboard takes control back', 'input', '1.5 s after the pad goes idle', B],
  LARP_IGNORE_PADS: ['Hide pads from the game', 'input', 'Physical pads are hidden from the game', B],
  // mouse and keyboard play (ab-1219). the two multipliers show 1 while their line is off: a multiplier's neutral value
  LARP_NATIVE_ACTIONS: ["The game's own PC actions", 'input', 'Wheel weapons, H headlights, G throw, X swaps shoulder (B with trigger keys)', B],
  LARP_WHEEL_ANCHOR_ACTIVE: ['Wheel weapons after loading', 'input', 'Wheel weapons work after loading, not anchored during it. 0 = old', INV],
  LARP_KEYBOARD_DRIVING: ['Keyboard driving', 'input', 'WASD pedals and steering, Space handbrake, G Q H horn, radio, lights', B],
  LARP_TRIGGER_KEYS: ['Adjustable trigger keys', 'input', 'With built-in PC controls, hold Z or X and tap - or + to adjust LT or RT.', B],
  LARP_DPAD_KEYS: ['Left Alt + WASD', 'input', 'Hold left Alt to use WASD as the D-pad with built-in controls.', B],
  LARP_KEY_PROMPTS: ['Keyboard icons', 'input', 'Show key caps with Xbox prompts. Live follows your last input.', B],
  LARP_WC_CHARGES: ['Heap byte accounting', 'performance', 'Only subtract memory that Windows let the layer commit.', INV],
  LARP_HISTORY_BOM: ['Windows pipeline lists', 'performance', 'Read the first entry even when the file starts with a UTF-8 marker.', INV],
  LARP_PAD_VIBRATION: ['Vibration strength', 'input', 'Adjust motors and DualSense audio haptics. Trigger force stays separate.', num('%', { min: 0, max: 100, step: 5, slider: true, unset: '100' })],
  LARP_PAD_FACE: ['Swap controller buttons', 'input', 'Change the action pairs on a controller. The icons keep their game labels.', pick(unset('Standard'), is('Swap A and B', 'ab'), is('Swap X and Y', 'xy'), is('Both pairs', 'both'))],
  LARP_PAD_TUNE: ['Controller dead zones', 'input', 'Set three dead zones together or use Test and tune in Controls.', pick(unset('Use Pad dead zone'), is('No filter', '0x0x0'), is('Light', '8x8x4'), is('Light, smooth', '8x8x4s'), is('Firm, smooth', '16x16x8s'))],
  LARP_GAS_RISE_MS: ['Progressive throttle', 'input', 'Time for W to reach full gas while driving. Releasing W cuts gas immediately.', pick(unset('Off'), is('250 ms', '250'), is('500 ms', '500'), is('900 ms', '900'))],
  LARP_FLIGHT_KEYS: ['Keyboard flight controls', 'input', 'In the pilot seat', B],
  LARP_FLIGHT_MOUSE: ['Mouse flies aircraft', 'input', 'The mouse pitches and rolls planes and helis', B],
  LARP_WALK_KEY: ['Walk key', 'input', 'Hold to walk. A key like L, or Mouse4', { kind: 'text' }],
  LARP_ADS_SENS: ['Aim sensitivity', 'input', 'Mouse look multiplier while aiming on foot. 0.1 to 2', num('x', { min: 0.1, max: 2, step: 0.05, unset: '1' })],
  LARP_KEY_STRENGTH: ['Key press strength', 'input', 'Keys and mouse buttons press LT and RT. Lower is analog throttle and brake', num('%', { min: 1, max: 100, step: 5, slider: true, unset: '100' })],
  LARP_MOUSE_SENS_VEHICLE: ['Mouse sensitivity in cars', 'input', 'Mouse look multiplier in cars. 0.05 to 10', num('x', { min: 0.05, max: 10, step: 0.05, unset: '1' })],
  LARP_MOUSE_SWIPE: ['Fast mouse swipes', 'input', 'Fast swipes are no longer dropped', B],
  LARP_MOUSE_CAMERA_STEADY: ['Steadier mouse camera', 'input', 'Slow frames keep their turn; a locked look stays still. 0 = old', INV],
  LARP_MOUSE_RAW_THREAD: ['Mouse on its own thread', 'input', 'Reads raw mouse input on its own thread, not through the game window', B],
  LARP_LMB_MELEE: ['Left click melee', 'input', 'Left click melees when unarmed', B],
  LARP_STICK_DRAG: ['Mouse moves the sticks in puzzles', 'input', 'Hold R or Mouse5 (right stick) or Mouse4 (left stick) and move the mouse', B],
  LARP_MAP_MOUSE: ['Map mouse', 'input', 'Wheel = the wheel zooms the map and the mouse stays captured', pick(is('Wheel', 'wheel'), unset('Not set'))],
  LARP_FIRST_PERSON_KEY: ['First person key', 'input', 'The key that toggles first person. Empty = F8. Off disables it', { kind: 'text', unset: 'F8' }],

  // audio
  LARP_AUDIO_BUFFER_MS: ['Audio buffer', 'audio', 'Sound decoded ahead. More rides heavy scenes without crackle', num('ms', { step: 10 })],
  LARP_AUDIO_LOCK: ['Keep audio memory loaded', 'audio', 'Against crackle in long sessions', B],
  LARP_XMA_BLOCK_COPY: ['Copy audio in blocks', 'audio', 'Copy decoded sound in batches at normal volume. Keep custom gain unchanged', INV],
  LARP_AUDIO_GAIN: ['Game volume', 'audio', 'A multiplier. 1 = as the game mixes it', num('x', { step: 0.05, unset: '1' })],
  LARP_AUDIO_REVERB: ['Reverb', 'audio', "The game's reverb", INV],
  LARP_DSP_AVX2: ['Fast reverb math', 'audio', 'AVX2 reverb and FFT math where the CPU has it. On by default; 0 = scalar', INV],
  LARP_XMA_DECODE_FIX: ['XMA quant step fix', 'audio', 'Fixes the XMA step at the exact bit boundary; stops bad steps on cut-off frames', INV],
  LARP_APU_RETAIN: ['Reuse Audio Buffers', 'audio', 'On by default. Sound buffers kept across activations, not remade', INV],

  // game and world
  LARP_WEATHER_FIX: ['Weather and seasons', 'game', 'Weather moves again', B],
  LARP_RAIN_FIX: ['Rain', 'game', 'Rainy weather really rains', B],
  LARP_WEATHER_ROWS: ['Weather rows in the F10 menu', 'game', 'Set or cycle the weather. Test on a spare save first', B],
  LARP_KEEP_AWAKE: ['Keep the PC awake', 'game', 'The PC and screen never sleep while the game runs', B],
  LARP_PHOTO: ['Photo mode', 'game', 'Saves PNGs to Pictures\\larp photos', INV],
  LARP_SAVE_WRITER: ['Save writer', 'game', 'Experimental: Report = timed inline. Writer thread hidden until fixed', pick(unset('Inline (off)'), is('Report (timed)', 'report'))],
  LARP_EXIT_GAME: ['Exit game in the pause menu', 'game', 'Adds the entry to the pause menu', B],
  LARP_OWNED: ['Add-ons you own', 'game', 'Store IDs with commas between. The log names the ones asked for', { kind: 'text', unset: 'None' }],
  // experimental multiplayer (Causeway docs/multiplayer.md): off = as always
  LARP_NATIVE_MODS: ['Experimental multiplayer', 'game', 'Needs sixm on first start. Off writes 0 and stays off in game', ZERO],
  LARP_COOP: ['Co-op with a friend', 'game', 'Host, paste a friend\'s invite code, or rejoin. Other builds: update first', { kind: 'text', unset: 'Off' }],
  LARP_COOP_NAME: ['Your co-op name', 'game', 'What friends see. 3 to 16 letters or digits', { kind: 'text', unset: 'Your last name' }],
  LARP_SIXM_UI: ['Raw sixm', 'game', 'Off: Causeway runs multiplayer. On: sixm with its own windows and updates', B],
  LARP_COOP_SESSION: ['Restore co-op preferences', 'game', 'Restore your sixm server, mode and autojoin choice after a co-op session', INV],
  LARP_NS_MULTIPLAYER: ['Multiplayer in game settings', 'game', 'Multiplayer rows on the game settings screen (Causeway tab, NativeSettings)', B],
  LARP_MODS: ['Mods folder', 'game', 'Where native mods are. Empty = mods beside larp.exe', PATH],

  // diagnostics and folders
  LARP_LOG: ['Log detail', 'diagnostics', 'What goes into play.log', { kind: 'text' }],
  LARP_CARD_WAIT_WATCH: ['Log long card waits', 'diagnostics', 'Logging only', B],
  LARP_CAPTURE_HDR10_PQ: ['HDR capture pictures', 'diagnostics', 'HDR capture and photo PNGs keep their colours (0 = old 8-bit capture)', INV],
  LARP_MEM_ACCOUNT: ['Log the video memory account', 'diagnostics', 'While over the memory target', B],
  LARP_STALL_S: ['Stall report after', 'diagnostics', 'A report when the game hangs this long', num('s', { min: 1, step: 1 })],
  LARP_LONG_FRAME_MS: ['Long frame log', 'diagnostics', 'A line for each frame longer than this. 0 = off', num('ms', { step: 50 })],
  LARP_CACHE_DIR: ['Shader cache folder', 'diagnostics', 'Where the shader and pipeline cache is', PATH],
  LARP_DATA_DIR: ['Saves and settings folder', 'diagnostics', 'Where saves and settings are', PATH],
  // layer v64 (Causeway 2.12.0): larp-more-better, VODKA, Shiraz, Tequila and Clancy ports
  LARP_MFG_BUILTIN: ['Built-in MFG unlocker', 'frames', 'On by default. Offer up to 5 generated frames on newer NVIDIA cards.', INV],
  LARP_D3D12_BG_MODE: ['D3D12 background work', 'performance', 'Default driver work, or no-work after pipelines drain.', pick(unset('No work'), is('Default', 'default'), is('Allowed', 'allowed'), is('No profiling', 'no-profiling'))],
  LARP_SAVE_RETRY: ['Retry busy save reads', 'game', 'On by default. Retry a save read that is busy four times over 0.4 s.', INV],
  LARP_STORE_MIN_FREE_GB: ['Keep disk space free', 'game', 'Free GB the texture cache store leaves on its drive. 0 turns it off.', num('GB', { min: 0, step: 1, unset: '50' })],
  LARP_LOW_RAM_GUARD: ['Low RAM guard', 'performance', 'On by default. Free decoded data and trim the shader cache when RAM is low.', INV],
  LARP_FRAME_PACING: ['Adaptive frame pacing', 'frames', 'On by default. Block on picture flips to steady frame timing.', INV],
  LARP_FRAME_WAITABLE_TIMER: ['High-resolution frame timer', 'frames', 'On by default. Wait on a reusable per-thread high-resolution timer.', INV],
  LARP_VSYNC: ['Explicit VSync', 'frames', 'Off by default. Present with VSync and exact refresh divisors.', B],
  LARP_ROAD_NORMAL_GRADIENTS: ['Shader fix: road normals', 'frames', 'Fixes road normal gradients. Needs the hash list', INV],
  LARP_READBACK_BOX: ['Exact texture read-backs', 'performance', 'On by default. Copy only the requested box and rows in read-backs.', INV],
  LARP_TEX_SHAPE_CACHE: ['Bounded texture shapes', 'performance', 'On by default. Cap the texture shape cache and release evictions outside locks.', INV],
  LARP_DS_PS5_FEEL: ['PS5 haptic feel', 'input', 'Auto applies the PS5 feel when a PlayStation pad is connected.', pick(unset('Auto'), is('On', '1'), is('Off', '0'))],
  LARP_DSTORAGE_INFLATE_RECLAIM: ['Free queued streaming copies', 'performance', 'On by default. Shed queued store copies when decode memory runs short.', INV],
  LARP_PANEL_KEY: ['Performance overlay key', 'display', 'Key that cycles the performance overlay. F10 stays the settings key.', pick(unset('F9'), is('F1', 'f1'), is('F2', 'f2'), is('F3', 'f3'), is('F4', 'f4'), is('F5', 'f5'), is('F6', 'f6'), is('F7', 'f7'), is('F8', 'f8'), is('F11', 'f11'), is('F12', 'f12'), is('Insert', 'insert'), is('Home', 'home'), is('End', 'end'), is('Page Up', 'pageup'), is('Page Down', 'pagedown'), is('Pause', 'pause'), is('Scroll Lock', 'scrolllock'), is('Print Screen', 'printscreen'), is('Off', 'off'))],
  LARP_SWAPCHAIN_BUFFERS: ['Swap chain buffers', 'display', 'Native buffers 2 to 4. Unset uses 3; 2 restores the old count.', num('', { min: 2, max: 4, step: 1, unset: '3' })],
  LARP_PRESENT_MAX_INFLIGHT: ['Presents in flight limit', 'frames', '0 disables. Otherwise 1 to 8 presents in flight; auto with FG off.', num('', { min: 0, max: 8, step: 1, unset: 'Auto' })],
  LARP_SL_PRELOAD: ['Start Streamline early', 'frames', 'Off by default. Load Streamline at startup even with frame generation off.', B],
  LARP_HAIR_TABLES: ['Snapshot hair colour tables', 'picture', 'On by default. Capture hair colour uploads at recording time.', INV],
  LARP_FED_CBV_SNAPSHOT: ['Snapshot fed CBVs', 'frames', 'On by default. Snapshot fed frame-heap CBV ranges when lists record.', INV],
  LARP_PROMOTED_CBV_BOUNDS: ['Bound table constant views', 'performance', 'On by default. Bind table constants to their real descriptor size.', INV],
  LARP_DRIVER_CACHE_PRESSURE_TRIM: ['Trim driver cache on RAM pressure', 'performance', 'On by default. Take mapped driver-cache views out when RAM runs low.', INV],
  LARP_DECAL_FINITE_MATH: ['Finite decal roots and reciprocals', 'frames', 'On by default. Guard decal roots and reciprocals against zero or bad input.', INV],
  LARP_HEAP_PASS_PARALLEL: ['Parallel heap pass', 'performance', 'On by default. Build the per-frame GPU heap view pass with a worker pool.', INV],
  LARP_COPY_MEMO: ['Per-list copy memo', 'performance', 'On by default. Remember shadow-copy lookups within a command list.', INV],
  LARP_HEAP_PASS_TRACE_MS: ['Log slow heap passes', 'diagnostics', 'Log heap passes slower than this many ms. 0 = off', num('ms', { min: 0, step: 1, unset: '' })],
  LARP_WAVEC_BARRIERS: ['Wave64 barrier merge', 'frames', 'On by default. Remove redundant shared-memory barriers in translated compute.', INV],
  LARP_FINITE_LEGACY_MUL: ['Finite legacy multiplies', 'frames', 'On by default (off on AMD). Prune legacy multiplies with no finite effect.', INV],
  LARP_REG_OPT: ['Shader register pressure relief', 'frames', 'On by default. Sink inputs, rematerialize cb0 loads and promote uniform regs.', INV],
  LARP_EXCHANGE_BANKS: ['Double-buffered wave exchange', 'frames', 'On by default. Alternate exchange banks in Wave64 and Wave32 splits.', INV],
  LARP_TILE_BALANCE_CLAMP: ['Clamp shadow tile balance cost', 'frames', 'On by default. Clamp the ray-traced shadow tile balance cost.', INV],
  LARP_SOUND_LEGACY_MULS: ['Shader fix: legacy multiplies', 'frames', 'Fixes legacy sound multiplies. Needs the hash list', INV],
  LARP_COLD_PSO_EVICT: ['Cold pipeline eviction', 'performance', 'Off by default. Let cold host pipelines go and rebuild from blobs.', B],
  LARP_COLD_PSO_AFTER_S: ['Cold pipeline age', 'performance', 'Seconds before a cold host pipeline is let go. Unset 120, floor 30.', num('s', { min: 30, step: 10, unset: '120' })],
  LARP_DSTORAGE_LOW_IO_PRIO: ['Low I/O priority for bulk reads', 'performance', 'Off by default. Hint bulk streaming reads as low priority.', B],
  LARP_DSTORAGE_MIP_NORMAL_PRIO: ['Normal priority for mip reads', 'performance', 'On by default. Keep foreground mip reads on a normal priority handle.', INV],
  LARP_LOG_HITCH_DETAIL: ['Log long-frame submission detail', 'diagnostics', 'Log the submission breakdown on long hitch reports. Off by default', B],
  LARP_FG_F9_ACCEPTED_PRESENT: ['Count generated frames after Present', 'frames', 'On by default. F9 counts generated frames only after an accepted Present.', INV],
  LARP_CARD_CBV_ZERO_PAD: ['Zero-pad short card CBVs', 'frames', 'On by default. Zero-pad short card constant-buffer copies to their slot.', INV],
  LARP_DISPLAY_MODE_ROW: ['One display mode row in F10', 'display', 'On by default. F10 offers Windowed, Borderless and Fullscreen in one row.', INV],
  LARP_WINDOW_MODE: ['Window mode', 'display', 'Windowed, borderless or fullscreen. Unset uses the F10 row or old fullscreen.', pick(unset('Game row'), is('Windowed', 'windowed'), is('Borderless', 'borderless'), is('Fullscreen', 'fullscreen'))],
  LARP_GEOMETRY_CHUNK_MB: ['Geometry chunk size', 'performance', '1 or 2 MiB chunks for streamed geometry. Unset keeps 4 MiB.', pick(unset('4 MiB'), is('1 MiB', '1'), is('2 MiB', '2'))],
  LARP_SHADER_CACHE_FAST_WRITE: ['Fast shader cache writes', 'performance', 'Off by default. Checksummed cache writes without a flush per entry.', B],
  LARP_REFLEX_CPU_SLEEP: ['Reflex sleep follows CPU load', 'frames', 'Auto adapts Reflex sleep to CPU load. Always keeps the old sleep.', pick(unset('Auto'), is('Always sleep', 'always'), is('Never sleep', 'never'))],
  LARP_CS_SPIN_FLOOR: ['Critical-section spin floor', 'performance', 'Spin floor in cycles, 1 to 16384. Off by default', num('', { min: 0, max: 16384, step: 1, unset: '' })],
  LARP_SHARPEN_IDLE_TRIM: ['Release idle sharpen scratch', 'performance', 'On by default. Free sharpen scratch and copy after 240 idle frames.', INV],
  LARP_WARP_IDLE_TRIM: ['Release idle Frame Warp targets', 'performance', 'On by default. Free Frame Warp margin targets and output when off.', INV],
  LARP_RR_IDLE_GUIDES: ['Release decoded RR guides when idle', 'performance', 'On by default. Free decoded guide targets when RR is refused or idle.', INV],
  LARP_CREATED_HINTS_SPLIT: ['Split draw hints from creation records', 'performance', 'On by default. Keep draw hints apart from creation record locks.', INV],
  LARP_PIPELINE_LOOKUP_FAST: ['Reuse pipeline lookup buffers', 'performance', 'On by default. Reuse root-key lookup storage and format shader names once.', INV],
  LARP_RESIDENCY_FAST_SETTLE: ['Fast residency settle', 'performance', 'On by default. Query only the matching paging fence when settling.', INV],
  // layer v64 Beer RR raw reflections and RT Ultra (larp-more-better v0.8.1)
  LARP_RR_RAW: ['Beer RR raw reflections', 'picture', 'Off by default. Raw reflections with DLSS Ray Reconstruction (RTX).', B],
  LARP_RR_RAW_TITLE: ['Beer RR title mode', 'picture', 'Beer, hooks or full. Needs LARP_RR_RAW=1 and DLSS Ray Reconstruction.', pick(unset('Off'), is('Beer', 'beer'), is('Hooks', 'hooks'), is('Full', 'full'))],
  LARP_RR_RAW_KEEP: ['Beer RR keep mask', 'picture', 'Cull keep mask in hex. Default 0x444; other masks need diagnostics.', { kind: 'text', unset: '0x444' }],
  LARP_RR_RAW_GUIDES: ['Beer RR guide layers', 'picture', 'On by default. Restore water and glass reflection guide layers.', pick(unset('Surfaces'), is('Off', 'off'))],
  LARP_RR_RAW_SPECMV: ['Beer RR specular motion vectors', 'picture', 'Off by default. Experimental specular motion vectors (diagnostics builds).', B],
  LARP_RR_RAW_PROBE: ['Beer RR probe', 'picture', 'Off by default. Log reflection probe frames: sparse or 1.', pick(unset('Off'), is('Sparse', 'sparse'), is('Full', '1'))],
  LARP_RR_HIT_DISTANCE: ['RR specular hit distance', 'picture', 'On by default. Supply the reflection hit-distance guide to DLSS RR.', INV],
  LARP_RR_HIT_SOURCE: ['RR hit-distance source', 'picture', 'Post-spatial resolve (default) or pre-spatial filter buffer.', pick(unset('Post-spatial'), is('Pre-spatial', 'prespatial'))],
  LARP_RR_HIT_FILTER: ['RR hit-distance filter', 'picture', 'Decode filter for hit distance: bilateral, nearest or legacy.', pick(unset('Bilateral'), is('Nearest', 'nearest'), is('Legacy', 'legacy'))],
  LARP_RR_DENOISER: ['RT reflection denoiser', 'picture', 'Stock (default), light or raw reflection denoising.', pick(unset('Stock'), is('Light', 'light'), is('Raw', 'raw'))],
  LARP_RR_RT_BLEND: ['RT opaque denoiser blend', 'picture', 'Off by default. Strip or raw opaque reflection denoising.', pick(unset('Off'), is('Strip', 'on'), is('Raw', 'raw'))],
  LARP_RT_ULTRA: ['RT Ultra preset', 'picture', 'Off by default. Auto, crisp, max or raw ray-tracing tuning.', pick(unset('Off'), is('Auto', 'auto'), is('Crisp', 'crisp'), is('Max', 'max'), is('Raw', 'raw'))],
  LARP_RT_EXPERIMENTAL: ['Experimental ray tracing', 'picture', 'Off by default. Enable Q2+ experimental ray tracing.', B],
  LARP_RT_GI_ULTRA: ['Ultra global illumination', 'picture', 'Off by default. Allow Ultra GI above High when Q3 is ready.', B],
  LARP_RT_Q3_PROBES: ['Q3 probe count', 'picture', 'Ray-tracing Q3 probe count: 32 (default), 16 or 8.', pick(unset('32'), is('16', '16'), is('8', '8'))],
  LARP_RT_PROBE_ATLAS_32: ['32-cell probe atlas', 'picture', 'Off by default. Raise the radiance probe atlas from 16 to 32.', B],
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

function shortName(name: string): string {
  const t = name.replace(/^LARP_/, '').toLowerCase().replace(/_/g, ' ')
  return t.charAt(0).toUpperCase() + t.slice(1)
}

/** a script comment as a hint: first letter capital */
function hintFrom(note: string): string {
  return note.charAt(0).toUpperCase() + note.slice(1)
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

export function featureOf(s: SwitchView, added?: boolean): Feature {
  const meta = META[s.name]
  return {
    name: s.name,
    label: meta ? meta[0] : shortName(s.name),
    hint: meta ? meta[2] : hintFrom(s.note) || 'New in the script. No description yet',
    // A release can mark a switch as new without moving it out of its category.
    group: meta ? meta[1] : 'new',
    tier: meta ? (meta[4] ?? (PLAYER_SWITCHES.has(s.name) ? 'player' : 'dev')) : 'dev',
    isNew: added ?? !meta,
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
    out.push({ label: 'Off', on: false })
  }
  for (const v of [s.def, s.eff]) {
    if (!out.some(ch => matches(ch, v))) {
      out.push(v.on ? { label: showVal(v.val), on: true, raw: v.val } : { label: 'Not set', on: false })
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
  if ((name === 'LARP_SL_BUFFERS' || name === 'LARP_FRAME_SPIN') && !Number.isInteger(n)) return null
  if (name === 'LARP_FRAME_SPIN') {
    if (n > 0) n = Math.max(n, 100)
  }
  // The two integer endpoints have special meanings to GameInput.
  // Never round a custom radius up into the XInput preset.
  if (name === 'LARP_PAD_DEADZONE') {
    if (n > 1) return null
    if (n < 1) n = Math.min(n, 0.9)
  }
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

/** the co-op mode the LARP_COOP value stands for: unset, "0" and "off" are play alone
 * (multiplayer.ps1 reads "0"/"off" as an explicit off that beats the game Settings row;
 * unset falls through to that row) */
export function coopMode(v: SwitchValue): 'alone' | 'host' | 'join' {
  if (!v.on) return 'alone'
  const t = unq(v.val).trim().toLowerCase()
  if (!t || t === '0' || t === 'off') return 'alone'
  return t === 'host' ? 'host' : 'join'
}

/** co-op explicitly off. Active "off", not unset: multiplayer.ps1 treats unset as
 * "ask the game's Settings row", "off" as authoritative off. */
export function coopOffOp(name = 'LARP_COOP'): Op {
  return { name, on: true, val: '"off"' }
}

/** what a poll may keep of the invite code: only a hosting poll replaces it, and it
 * replaces it even with null (file gone); a non-hosting poll keeps nothing, so a code
 * from an earlier hosting session can never outlive the mode that produced it */
export function pollCode(hosting: boolean, fetched: string | null): string | null {
  return hosting ? fetched : null
}
/**
 * What the join field accepts, and why not when it refuses: a Causeway invite
 * (sixm-xxxx-xxxx-xxxx, optionally the host build tag -tttt), a plain sixm
 * code, host:port, or rejoin. Anything else saved as LARP_COOP would only fail
 * unexplained in the game, so the field says what shape is expected instead.
 */
export interface CoopJoinCheck {
  ok: boolean
  hint: string
}

export function coopJoinCheck(text: string): CoopJoinCheck {
  const t = text.trim()
  if (!t) return { ok: false, hint: 'Paste the invite code your friend sent.' }
  const low = t.toLowerCase()
  if (low === 'host') return { ok: false, hint: 'Host is the Host button above. To join, paste a friend\'s invite code.' }
  if (low === 'off' || low === '0') return { ok: false, hint: 'Turn off multiplayer for solo play. To join, paste a friend\'s invite code.' }
  if (/[\s"'`$]/.test(t)) return { ok: false, hint: 'One word only: remove spaces and quotes, and paste the whole code your friend copied.' }
  if (t.length > 200) return { ok: false, hint: 'That is longer than any invite code. Copy it again from your friend.' }
  if (low === 'rejoin') return { ok: true, hint: '' }
  // sixm's reader accepts o/i/l as 0/1/1. The Causeway build tag is compared literally.
  if (/^sixm-[0-9a-tv-z]{4}-[0-9a-tv-z]{4}-[0-9a-tv-z]{4}(-[0-9a-hjkmnp-tv-z]{4})?$/i.test(t)) return { ok: true, hint: '' }
  const port = /^(?:\[[0-9a-fA-F:]+\]|[\w.\-]+):(\d{1,5})$/.exec(t)
  if (port) {
    const n = Number(port[1])
    return n >= 1 && n <= 65535 ? { ok: true, hint: '' } : { ok: false, hint: 'The port after the colon must be a number from 1 to 65535.' }
  }
  return {
    ok: false,
    hint: 'That does not look like an invite code. A Causeway code looks like sixm-xxxx-xxxx-xxxx-tttt, or use host:port (for example 203.0.113.7:30120). Copy it again from your friend.',
  }
}

/** a co-op status line as shown outside the invite row: the code itself stays in
 * the invite row (and out of stored dismissals and other apps), the words remain */
export function coopStatusShown(status: string): string {
  return status
    .replace(/invite code:\s*sixm-[a-z0-9-]+/gi, 'Invite code below')
    .replace(/\bsixm-[a-z0-9-]+\b/gi, 'the invite code')
}

/** a status line that says co-op did not happen (a different build, the server
 * never started, nothing to rejoin): success lines ("server up", "ready",
 * "joining") are false */
export function coopStatusBlocked(status: string | null | undefined): boolean {
  if (!status) return false
  return /different build|update first|could not be checked|not installed|did not start|not hosting|could not|no friend|no local app data|not the expected file|no layer exe/i.test(status)
}

/** minutes left of the 15-minute crash-rejoin offer (the backend drops the offer after it) */
export function coopCrashLeft(minutes: number): number {
  const m = Number.isFinite(minutes) ? Math.max(0, Math.floor(minutes)) : 0
  return Math.max(0, 15 - m)
}

/** what to try when a friend cannot get in (host) or you cannot get in (join),
 * from sixm's HOSTING.md: UPnP, forwarding UDP 30120, a shared address, a UDP tunnel */
export function coopHelpLines(mode: 'host' | 'join' | 'alone'): string[] {
  if (mode === 'host')
    return [
      'Turn on UPnP in your router, or forward UDP port 30120 (UDP, not TCP) to this PC. sixm asks the router itself over UPnP and closes the port when the server stops.',
      'On a shared address (some mobile and office internet), UPnP and forwarding may not help: ask your provider for a public IPv4 address, or use a tunnel that supports UDP (for example playit.gg) forwarding to localhost:30120, then put its endpoint in play\\coop-server\\server.toml under [list] as public = "host:port".',
      'Allow sixm-server through the Windows firewall (Settings, PC checks, "Co-op hosting through the Windows firewall"), and allow it if Windows asks when the server first starts.',
      'Have your friend copy a fresh invite from here: the code ends with a 4-character build tag, and both of you need the same Causeway release and game version.',
    ]
  if (mode === 'join')
    return [
      'Copy the whole code: a Causeway invite is sixm-xxxx-xxxx-xxxx-tttt. The last 4 characters are the host\'s build tag; one missing or mistyped character will not join.',
      'Both of you need the same Causeway release and the same game version. If the build tag differs, update first, then paste the code again.',
      'Check your friend is still hosting (their game open, co-op on Host). If only some friends cannot get in, it is usually the host\'s network: UPnP, UDP 30120 forwarding, or a UDP tunnel on their side (see the Host help).',
    ]
  return []
}

/** the ready check the start script wrote (play\\coop-ready.txt), as the notes worth
 * showing in the multiplayer card: the firewall while hosting, and a DualSense with
 * no SDL3.dll. Null when it has nothing to say (or was never written). */
export function coopReadyNote(text: string | null | undefined, hosting: boolean): string | null {
  if (!text) return null
  const notes: string[] = []
  for (const line of text.split(/\r?\n/)) {
    const eq = line.indexOf('=')
    if (eq < 0) continue
    const key = line.slice(0, eq).trim().toLowerCase()
    const val = line.slice(eq + 1).trim()
    if (hosting && key === 'firewall' && /not allowed/i.test(val))
      notes.push('Firewall: sixm-server is not allowed yet, so friends may not reach you. Settings, PC checks: "Co-op hosting through the Windows firewall" adds the rule.')
    else if (key === 'dualsense' && /no SDL3/i.test(val))
      notes.push('DualSense: no SDL3.dll in bin, so sixm cannot read that pad. Other pads and the keyboard still work.')
  }
  return notes.length ? notes.join(' ') : null
}

/* ---------------------------------------------------------------------------
 * words
 * ------------------------------------------------------------------------ */

/** a state in the feature's own words, for "daily: ..." */
export function stateText(s: SwitchView, f: Feature, v: SwitchValue): string {
  const c = f.control
  switch (c.kind) {
    case 'bool':
      return boolOn(c, v) ? 'On' : 'Off'
    case 'enum':
    case 'variants': {
      const all = choicesOf(s, c)
      return all[choiceIndex(all, v)]?.label ?? (v.on ? showVal(v.val) : 'Not set')
    }
    case 'number':
      return v.on ? `${unq(v.val)} ${c.unit}` : c.unset !== undefined ? (/^[\d.,-]/.test(c.unset) && c.unit ? `${c.unset} ${c.unit}` : c.unset) : 'Not set'
    case 'text':
      return v.on ? unq(v.val) : (c.unset ?? 'Not set')
    default:
      return v.on ? showVal(v.val) : 'Off'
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
  if (/^"(?:0|off|none)"$/.test(val)) {
    return { ...base, label: 'Translator only', easyLabel: 'Translator only', tip: 'Skip shader replacements and use translated shaders for every pass.' }
  }
  if (!dir) {
    return { ...base, label: 'Default', easyLabel: 'Standard', tip: 'The tested everyday shaders', easy: true }
  }
  if (d === 'safe-guess') {
    return { ...base, label: 'Safe guess', easyLabel: 'Other: safe guess', warn: 'Broken in game', tip: about || 'White skin and smeared terrain in game. Default + the low-risk rewritten shaders' }
  }
  if (d === 'forks' || d === 'forks-oceanfix') {
    const label = d === 'forks' ? 'Forks' : 'Oceanfix'
    return { ...base, label, easyLabel: `Other: ${label.toLowerCase()}`, warn: 'Broken indoors', tip: 'The whole fork pack. Corrupts the picture indoors' }
  }
  if (d.startsWith('grp-')) {
    const group = d.slice(4).replace(/[-_]+/g, ' ')
    return {
      ...base,
      label: `Experimental: ${group}`,
      easyLabel: `Test: ${group}`,
      warn: d === 'grp-gi-lighting' ? 'Likely broken' : '',
      experimental: true,
      tip: about || `Default + the ${group} group of the fork pack`,
    }
  }
  // any other pack folder the rig adds (e.g. narrow-try): untested until the owner says otherwise
  const name = d.replace(/[-_]+/g, ' ')
  return { ...base, label: `Experimental: ${name}`, easyLabel: `Test: ${name}`, experimental: true, tip: about || 'A newer test pack, untested in game' }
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
    .map(f => {
      const option = describePack(f.val, f.about)
      if (!s.shaderAuto || key(f.val) !== key(s.def.val)) return option
      return { ...option, label: 'Automatic', easyLabel: 'Automatic', tip: 'Use bundled replacements when available. Otherwise use translated shaders.' }
    })
    .map((o, i) => ({ o, i }))
    .sort((a, b) => rank(a.o) - rank(b.o) || a.i - b.i)
    .map(({ o }) => ({ ...o, current: s.eff.on && key(o.val) === key(s.eff.val) }))
}

/** what easy mode lists: standard, and the saved pick whatever it is */
export function easyShaderOptions(all: ShaderOpt[]): ShaderOpt[] {
  return all.filter(o => o.easy || o.current)
}
