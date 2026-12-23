// The feature layer of the all-switches page: `node --test tests/` (Node 22.18+ strips the types).
// Synthetic switches only; the last test also reads the daily script when it is on this machine,
// to say which of its switches the table does not know yet.

import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { test } from 'node:test'
import { guideRows, settingsKey, inputChanges, inputMode, promptMode, promptChanges, promptModes } from '../src/input-guide.ts'

test('Button prompts show the actual mode. Reading or changing the icons never edits input policy', () => {
  assert.equal(promptMode('"follow"', false, false), 'live')
  assert.equal(promptMode('AUTO', false, false), 'auto')
  assert.equal(promptMode('', false, true), 'auto')
  assert.equal(promptMode('"DUALSENSE"', true, true), 'playstation')
  assert.equal(promptMode('pad', false, false), 'auto')
  assert.equal(promptMode('pad', false, true), 'xbox')
  assert.equal(promptMode('xbox', true, true), 'keyboard')
  assert.equal(promptMode('live', true, false), 'live')
  for (const m of Object.keys(promptModes)) {
    const [prompts, caps] = promptChanges(m, true)
    assert.equal(prompts.name, 'LARP_PROMPTS')
    assert.equal(caps.name, 'LARP_KEY_PROMPTS')
    assert.equal(caps.on, m === 'keyboard')
    assert.equal(promptMode(prompts.val!, caps.on, false), m)
  }
  assert.deepEqual(promptChanges('keyboard', false), [])
  assert.deepEqual(promptChanges('auto', false), [{ name: 'LARP_PROMPTS', on: true, val: '"auto"' }])
  assert.deepEqual(promptChanges('not-a-mode', true), [])
  assert.deepEqual(promptChanges('constructor', true), [])
})

test('Input picks one consistent mouse policy, including older daily scripts', () => {
  assert.equal(inputMode(true, 'gamepad'), 'pad')
  assert.equal(inputMode(true, ''), 'kbm')
  assert.equal(inputMode(false, 'mnk'), 'kbm')
  assert.equal(inputMode(false, ''), 'auto')
  assert.deepEqual(inputChanges('kbm', true), [
    { name: 'LARP_KEYBOARD', on: true, val: '"1"' },
    { name: 'LARP_CONTROLS', on: true, val: '"mnk"' },
  ])
  assert.ok(inputChanges('auto', true).every(o => !o.on))
  assert.deepEqual(inputChanges('pad', false), [{ name: 'LARP_KEYBOARD', on: false }])
  assert.deepEqual(inputChanges('other', true), [])
})

test('The in-game key guide reflects the selected profile and actual switches', () => {
  const full = { mode: 'kbm' as const, builtin: true, menu: true, live: true, quickHide: true,
    walk: 'L', driving: true, flying: true, drag: true }
  const keys = guideRows(full).map(([key]) => key)
  for (const key of ['Mouse 4', 'L', 'Shift + F9', 'Ctrl + F9', 'F10', 'F2', 'W / S']) assert.ok(keys.includes(key))
  const pad = { ...full, mode: 'pad' as const, menu: false, quickHide: false }
  assert.deepEqual(guideRows(pad).map(([key]) => key), ['F9'])
  const hot = { ...pad, meterPad: true, padMenu: true, reset: true }
  assert.deepEqual(guideRows(hot).map(([key]) => key), ['F9', 'L3 + R3'])
  assert.deepEqual(guideRows({ ...hot, menu: true, menuKey: 'F6' }).map(([key]) => key), ['F9', 'L3 + R3', 'F6', 'View + Menu', 'Backspace'])
  assert.ok(!guideRows({ ...hot, menu: true, menuKey: null }).some(([key]) => key === 'F10'))
  assert.deepEqual(guideRows({ ...hot, menu: true }).map(([key]) => key), ['F9', 'L3 + R3', 'F10', 'View + Menu', 'Backspace'])
  const standard = guideRows({ ...full, builtin: false }).map(([key]) => key)
  assert.ok(standard.includes('Left click') && !standard.includes('Mouse 4'))
  const precision = { ...full, triggerKeys: true }
  assert.ok(guideRows({ ...full, dpadKeys: true }).some(([key]) => key === 'Left Alt + WASD'))
  assert.ok(!guideRows({ ...full, builtin: false, dpadKeys: true }).some(([key]) => key === 'Left Alt + WASD'))
  assert.ok(guideRows({ ...full, throttle: '500' }).some(([key, s]) => key === 'W / S' && s.includes('500 ms')))
  assert.ok(!guideRows({ ...full, driving: false, throttle: '500' }).some(([, s]) => s.includes('500 ms')))
  assert.ok(guideRows({ ...precision, shoulder: true }).some(([key]) => key === 'B'))
  assert.ok(guideRows({ ...full, shoulder: true }).some(([key]) => key === 'X'))
  assert.equal(guideRows(precision).filter(([key]) => key === 'Z / X' || key === '− / +').length, 2)
  assert.ok(!guideRows({ ...precision, builtin: false }).some(([key]) => key === '− / +'))
  assert.ok(!keys.includes('Z / X'))
})

import {
  boolOn,
  boolOp,
  choiceIndex,
  choiceOp,
  choicesOf,
  coopCode,
  coopCrashLeft,
  coopHelpLines,
  coopJoinCheck,
  coopMode,
  coopReadyNote,
  coopStatusBlocked,
  coopStatusShown,
  easyShaderOptions,
  featureOf,
  GROUPS,
  lineText,
  META,
  numberOp,
  numberShown,
  packDir,
  quote,
  shaderOptions,
  showVal,
  stateText,
  textOp,
} from '../src/features.ts'
import type { Control } from '../src/features.ts'
import { explain, IMPACT } from '../src/impact.ts'
import { LAYER_RELEASES as layersWithNotes } from '../src/layer-changelog.ts'
import type { SwitchValue, SwitchView } from '../src/types.ts'

import { parse } from './switch-fixture.ts'
import { sameNonemptyResults, switchMatches } from '../src/switch-search.ts'

const one = (line: string): SwitchView => parse(line)[0]
const withEff = (s: SwitchView, eff: SwitchValue): SwitchView => ({ ...s, eff, overridden: true })
const bool = (c: Control) => {
  assert.equal(c.kind, 'bool')
  return c as Extract<Control, { kind: 'bool' }>
}

const INVERTED = [
  'LARP_QUAD_FAINT_HIDE', 'LARP_KEPT_HOLE_CREDIT', 'LARP_TITLE_WINDOW', 'LARP_HDR_UI_PREMULT',
  'LARP_MIPS_COMPLETE_REPAIR', 'LARP_WATCH_AFTER_WRITE', 'LARP_BUDGET_FIT', 'LARP_LAYOUT_CACHE',
  'LARP_SCALE_NAMES', 'LARP_PRESENT_GAPS',
  'LARP_NGX_HANDOFF',
  'LARP_CRASH_RECORD',
  'LARP_FENCE_TARGET', 'LARP_URGENT_READS', 'LARP_STREAMED_RANGES', 'LARP_UPLOAD_CURSOR',
  'LARP_SHADOW_EDGES', 'LARP_NGX_OVERLAP',
  'LARP_WC_CHARGES', 'LARP_HISTORY_BOM',
  'LARP_F10_SETTLE', 'LARP_MAP_KEYS',
  'LARP_F10_ORDER', 'LARP_DS_RELEASE_RETRY', 'LARP_SHORT_SPIN', 'LARP_SAMPLER_FILL', 'LARP_WHEEL_RELEASE', 'LARP_WARM_SESSION', 'LARP_WINDOW_REPORT',
  'LARP_ALIAS_HEADROOM', 'LARP_ALIAS_SWEEP', 'LARP_RT_DECODE_POOL', 'LARP_MIPS_CPU_DETILE_ONCE', 'LARP_DSTORAGE_DIRECT_MIP',
  'LARP_BUFFER_SEQ_ISOLATE', 'LARP_IA_DEDUP', 'LARP_RR_FEATURE_RESET', 'LARP_RT_INSTANCE_SANITIZE',
  'LARP_NGX_RELEASE_ASYNC', 'LARP_RAIN_ATMOSPHERE_SYNC', 'LARP_MENU_SIDES', 'LARP_COPY_SLABS_LATE_FIX',
  'LARP_RR_KEEP_USABLE_GBUFFER', 'LARP_CARDMEM_REPORT', 'LARP_HITCH_UNATTRIBUTED', 'LARP_SL_TOKEN_CACHE',
  'LARP_UI_AREA_FILTER', 'LARP_SL_STALL_RESTART', 'LARP_DSTORAGE_SPLIT_RETRY', 'LARP_NVPROFILE_PRESERVE_HEAP',
  'LARP_PAGER_SLOT_REST', 'LARP_SL_FRESH_OPTIONS', 'LARP_PRESSURE_RELIEF', 'LARP_PAGING_SHED', 'LARP_DESCRIPTOR_FAST',
  'LARP_PHOTO',
  'LARP_CAPTURE_HDR10_PQ',
  'LARP_AUDIO_REVERB',
  'LARP_RT_BATCH',
  'LARP_DS_PLAYER_INDEX',
  'LARP_KEEP_DRAWN_PIPELINES',
  // layer v58: on by default, a "0" line turns them off
  'LARP_ALIAS_SYNC', 'LARP_FG_RESET_KEPT', 'LARP_PAGER_SMALL_BUDGETS', 'LARP_MVFG_GRID_SCALE',
  // layer v59: on by default, a "0" line turns it off
  'LARP_ALIAS_LET_GO',
  // layer v60: on by default, a "0" line turns them off
  'LARP_DESC_READ_YIELD', 'LARP_REFLEX_FIRST_FLIP', 'LARP_XMEM_STALE_RESERVATIONS',
  // layer v61: on by default, a "0" line turns it off
  'LARP_D16_BIAS',
  // layer v62: on by default, a "0" line turns them off
  'LARP_BARRIER_COMPUTE_WRITES', 'LARP_REFLEX_SLEEP_GUARD', 'LARP_RT_SHORT_SCRATCH',
  // layer v64: on by default, a "0" line turns them off
  'LARP_MFG_BUILTIN', 'LARP_SAVE_RETRY', 'LARP_LOW_RAM_GUARD', 'LARP_FRAME_PACING',
  'LARP_FRAME_WAITABLE_TIMER', 'LARP_ROAD_NORMAL_GRADIENTS', 'LARP_READBACK_BOX',
  'LARP_TEX_SHAPE_CACHE', 'LARP_DSTORAGE_INFLATE_RECLAIM', 'LARP_HAIR_TABLES',
  'LARP_FED_CBV_SNAPSHOT', 'LARP_PROMOTED_CBV_BOUNDS', 'LARP_DRIVER_CACHE_PRESSURE_TRIM',
  'LARP_DECAL_FINITE_MATH',
  'LARP_HEAP_PASS_PARALLEL', 'LARP_COPY_MEMO',
  'LARP_WAVEC_BARRIERS', 'LARP_FINITE_LEGACY_MUL', 'LARP_REG_OPT', 'LARP_EXCHANGE_BANKS', 'LARP_TILE_BALANCE_CLAMP', 'LARP_SOUND_LEGACY_MULS',
  'LARP_DSTORAGE_MIP_NORMAL_PRIO', 'LARP_FG_F9_ACCEPTED_PRESENT', 'LARP_CARD_CBV_ZERO_PAD', 'LARP_DISPLAY_MODE_ROW', 'LARP_SHARPEN_IDLE_TRIM', 'LARP_WARP_IDLE_TRIM', 'LARP_RR_IDLE_GUIDES', 'LARP_CREATED_HINTS_SPLIT', 'LARP_PIPELINE_LOOKUP_FAST', 'LARP_RESIDENCY_FAST_SETTLE',
  // layer v64: Beer RR raw reflections and RT Ultra (on by default bools)
  'LARP_RR_HIT_DISTANCE',
  // ab-1226: on in the build, a "0" line turns them off
  'LARP_AUDIO_MMCSS',
  'LARP_BARRIER_MERGE',
  'LARP_CPU_WAVE1',
  'LARP_FG_RESUME',
  'LARP_FG_OFF_HOLD',
  'LARP_FG_OFF_CLEANUP',
  'LARP_HEAP_LOCK_ALLOC',
  'LARP_MVFG_RETIRE',
  'LARP_SL_39_BACKOFF',
  'LARP_SL_MIDFRAME_WAIT_BOUND',
  'LARP_NGX_PACING',
  'LARP_FG_REPORT',
  'LARP_FPS_MONITOR',
  'LARP_F9_GUIDE', 'LARP_PANEL_SMALL_DETAIL',
  'LARP_CARD_COPY_INDEX',
  'LARP_BUFFER_GUARD',
  'LARP_MENU_COAST', 'LARP_OVERLAY_DIRECT', 'LARP_OVERLAY_FIT',
  'LARP_PROXY_REPORT',
  'LARP_MENU_KEYS', 'LARP_PERF_PAD', 'LARP_PAD_LOST_NOTICE',
  'LARP_LIVE_MOUSE', 'LARP_BUILTIN_BINDINGS', 'LARP_MNK_TOLERANT', 'LARP_RR_DECODE_RING', 'LARP_VRAM_PRESSURE', 'LARP_NS_LIVE',
  'LARP_RR_SANITIZE_COLOR', 'LARP_DLSS_JITTER_32',
  'LARP_VRAM_TRIM', 'LARP_MID_TIER_COMPACT', 'LARP_COMMIT_GIVE_BACK', 'LARP_CARD_POOL', 'LARP_DLSS_SR_IDLE_RELEASE',
  'LARP_KEPT_RAM_GATE', 'LARP_RT_OWN_COMPACTION', 'LARP_RT_TRANSIENT_POOL',
  'LARP_LOAD_VEC', 'LARP_PHI_FORWARDERS', 'LARP_CBV_REMAT', 'LARP_LOCAL_SCHED', 'LARP_FUSE_CBV_ROWS',
  'LARP_BUFFER_RADIX', 'LARP_CAS_SHARPEN', 'LARP_HDR_AUTO',
  'LARP_COOP_SESSION',
  'LARP_WARM_PROFILES',
  'LARP_RETIRE_GROUPS',
  'LARP_XMA_BLOCK_COPY',
  'LARP_DLSS_INPUT_GUARDS',
  'LARP_SL_RESUME_RESET',
  'LARP_SL_RESIZE_RESET',
  'LARP_SL_SETOPTIONS_STRICT',
  'LARP_OPT_FENCE_WAIT',
  'LARP_SUBMIT_AHEAD',
  'LARP_VODKA_MIPS_WAVE',
  'LARP_VODKA_SCRATCH_WORDS',
  'LARP_VODKA_VBIB_DEDUP',
  'LARP_RT_BUILD_BARRIERS',
  // kit 7b
  'LARP_SETTINGS_REREAD',
  'LARP_VISE',
  'LARP_VISE_WAIT_ATTACH',
  'LARP_VISE_STATUS_DEFAULT',
  'LARP_NS_XML',
  'LARP_DS_HID_RETRY',
  'LARP_DS_PLAYER_LED',
  // ab-1228 kit 3
  'LARP_BVH_GUARD',
  'LARP_BVH_INDEX_GUARD',
  'LARP_RT_DECODE_BOUNDS',
  'LARP_RT_UPDATE_REVALIDATE',
  'LARP_CARD_NONLOCAL_PRESSURE',
  'LARP_SHARPEN_UPSCALED',
  'LARP_SHARPEN_HDR_SAFE',
  'LARP_ALIAS_REVALIDATE',
  'LARP_HEAP_RETRY',
  'LARP_CRASH_PAGE_SAFE',
  'LARP_MIPS_UNLOCKED_READ',
  'LARP_SUBRENDER_STRICT',
  'LARP_SUBRENDER_TLS_CACHE',
  'LARP_FILL_BATCH',
  'LARP_WARM_MANIFEST_INPUTS',
  'LARP_THICK_SLABS',
  'LARP_INT16_INLINE_F32',
  'LARP_READFIRSTLANE_ONE_SELECT',
  'LARP_LANE_UNIFORM_IMPLICIT',
  'LARP_DPP_ROW_MASK_CONSOLE',
  'LARP_DECODE_FIXES',
  'LARP_INLINE_F64_BITS',
  'LARP_PAIRS_FIXES',
  'LARP_LANE_PAIRS_NVIDIA',
  'LARP_WIDEN_BARRIER_REFUSE',
  'LARP_OPT_CANON_CMP',
  'LARP_SAVE_COPY_SPACE',
  'LARP_SAVE_BLOB_SIZE',
  'LARP_STORAGE_USAGE_ERR',
  'LARP_STREAM_8GB_HEADROOM',
  'LARP_STORAGE_PROMPT_WRITABLE',
  'LARP_MANIFEST_SIZE_SAT',
  'LARP_XMEM_MAP_OVERFLOW',
  'LARP_DSTORAGE_READ_RANGE',
  'LARP_DSTORAGE_STAGING_CLAMP',
  'LARP_BUFFER_EXTENT',
  'LARP_KEEP_WORLD_LOAD',
  'LARP_TIMER_RES',
  'LARP_IMAGE_TMP_UNIQUE',
  'LARP_MOUSE_PACKET_ATOMIC',
  'LARP_PS_SLOT_KEEP',
  'LARP_XG_TILING_NULL',
  // kits 4 to 7a
  'LARP_DSTORAGE_PANIC_GUARD',
  'LARP_ALIAS_PAGES_MAX',
  'LARP_CONSOLE_SAFE',
  'LARP_SCRATCH_MIDDLE',
  'LARP_RESIDENT_ASK',
  'LARP_CUBE_LEAST_LEVEL',
  'LARP_ISA_BITWISE_MODS',
  'LARP_CVT_RPI_EXACT',
  'LARP_GET_LOD_COORDS',
  'LARP_SCALAR_ADD_SCC',
  'LARP_IMAGE_G16_ADDR',
  'LARP_DS_WRAP_DATA',
  'LARP_TYPED_HEAP_ATOMICS',
  'LARP_INT_MEDIAN_BOUNDS',
  'LARP_RAY_TMIN_CLAMP',
  'LARP_RAY_EXTENT_BITS',
  'LARP_F16_RNE_FAST',
  'LARP_FENCE_NO_INIT',
  'LARP_TEX_BLOCK_STREAMING',
  'LARP_TEXHEAP_RETRY',
  'LARP_UPLOAD_ARENA_SHARED',
  'LARP_PRELOAD_NO_DEPTH',
  'LARP_ALIAS_FLOAT_SPLIT',
  'LARP_MIPS_READ_POOL',
  'LARP_TEXTURE_ALLOC_INFO_CACHE',
  'LARP_ASYNC_RESIDENT',
  'LARP_GPU_DETILE',
  'LARP_ICACHE_FLUSH',
  'LARP_CRASH_STDERR_SAFE',
  'LARP_CRASH_REGS',
  'LARP_SETTINGS_BOM',
  'LARP_WHEEL_KEYS_LB',
  'LARP_LEAN_GAMEPLAY_CAM',
  'LARP_PROMPTS_PAD',
  'LARP_ACHIEVEMENTS',
  'LARP_ZIPLOGS_DECODE',
  'LARP_VEHICLE_LOG_INFO',
  'LARP_LIT_TILES',
  'LARP_DSTORAGE_LEN_ONCE',
  'LARP_UPLOAD_EPOCH',
  'LARP_PANIC_RECOVER',
  'LARP_BLAS_BUFFERS_ONCE',
  'LARP_DOT4_I8',
  'LARP_WARM_MANIFEST_ALIAS',
  'LARP_WARM_MANIFEST_LCITY',
  'LARP_WORLD_LOAD_HIGH_CAP',
  'LARP_WORLD_PIPE_SERIAL',
  'LARP_PAD_HAPTICS_REARM',
  'LARP_DS_HAPTICS_FLAGS',
  'LARP_DS_BT_HAPTICS',
  'LARP_PAD_MIXER_GUARD',
  'LARP_CARDMEM_ZERO_BUDGET',
  'LARP_READBACK_UPLOAD_SNAPSHOT',
  'LARP_COPYBACK_RETAIN',
  'LARP_THIN_LIST_RELEASE',
  'LARP_XGAMESAVE_READ_LENGTH',
  'LARP_XMA_DECODE_FIX',
  'LARP_APU_RETAIN',
  'LARP_CONSOLE_ORDERLY',
  'LARP_DIRECT_BITCODE',
  'LARP_FMA_SPLIT',
  'LARP_D3D_BG_IDLE',
  'LARP_PERMLANE_LANES',
  'LARP_MENU_FAST_PAINT',
  'LARP_COMPARE_COALESCE',
  'LARP_LOOP_EXIT',
  'LARP_JOIN_EDGES',
  'LARP_VODKA_SHADERS',
  'LARP_NARROW_INDIRECT',
  'LARP_CARDED_FIRST',
  'LARP_SPARSE_UNMAP_ORDER',
  'LARP_BARRIER_RANGE',
  'LARP_RECT_PIECE_LIVE',
  'LARP_ROOT_CBV_ZEROS',
  'LARP_ROOT_BIND_VALID',
  'LARP_PAGER_EPOCH',
  'LARP_RT_TABLE_RELEASE',
  'LARP_RT_SKIP_SMALL_RUNS',
  'LARP_ZLIB_OVERFLOW_PROVE',
  'LARP_DSP_AVX2',
  'LARP_VIEW_CUT',
  'LARP_RECORD_PRIORITY',
  'LARP_TARGETED_BARRIERS',
  'LARP_WINDOW_CLEAR_OF_TAKEN',
  'LARP_FAST_FP',
  'LARP_FEED_OUTSIDE_FAST',
  // ab-1227 kit 2: on in the build, no script line yet
  'LARP_CARD_WAIT_BOUNDED',
  'LARP_BARRIER_HOLD',
  'LARP_FINALS_FAST',
  'LARP_RT_COUNTS_VRAM',
  'LARP_COMMIT_GUARD_RESUME',
  'LARP_SL_PICTURE_EXTENT',
  'LARP_INDIRECT_SPLIT4',
  'LARP_COMPACT_EXPORTS',
  'LARP_BOUNDED_SCALAR_READS',
  'LARP_ROUNDED_POINT_SAMPLES',
  'LARP_IDLE_LDS_LOCAL',
  'LARP_STACKS_SAFE',
  'LARP_DS_FULL_PRESS',
  'LARP_MENU_TAB_SOLID',
  'LARP_F10_STICK_RELEASE',
  'LARP_MENU_KEEP_SCROLL',
  'LARP_CAP_LIVE',
  'LARP_FOLDER_UNQUOTE',
  'LARP_ZIPLOGS_CONTROLS',
  'LARP_AGILITY_SCAN',
  'LARP_LOG_WARN',
  'LARP_DSTORAGE_WORKERS_CHECK',
  'LARP_MAP_DRAG_WIDE',
  'LARP_RAM_GUARD',
  'LARP_BULK_16G',
  'LARP_WATCHDOG_FEED_IDLE',
  'LARP_LIVE_STATE_REUSE',
  'LARP_PENDING_PIPELINE_BOX',
'LARP_DSTORAGE_CLOSE_RELEASE',
  'LARP_DSTORAGE_NORMAL',
  'LARP_ALIAS_OVERLAP_LIMIT',
  'LARP_WARM_MANIFEST',
  'LARP_RESOURCE_DESC1',

  'LARP_JOIN_WAKE',
  'LARP_VODKA_HOSTED_LOCKFREE',
  'LARP_VODKA_STAGE_QUICK',
  'LARP_VODKA_ARENA_CACHE',
  'LARP_VODKA_VAS_SKIP',
  'LARP_VODKA_BYTE_VIEWS',
  'LARP_VODKA_AVX2_COPY',
  'LARP_VODKA_MIPS_TRIM_ONCE',
  'LARP_VODKA_SKIP_USED_BY',
  // vodka 0.7.4 pickup: on in the build, a commented "0" line restores the old path
  'LARP_REPLAY_DIRTY_FAST',
  'LARP_DESC_SPIN_YIELD',
  // larpcity PR #6859 pickup: on in the build, a commented "0" line restores the old wait
  'LARP_FENCE_LATCH',
  // larpcity PRs #6856/#6855 pieces pickups: on in the build, a commented "0" line restores the old behaviour
  'LARP_PIECES_RELEASE_TAKE',
  'LARP_PIECES_UPLOAD_ACCOUNT',
  // deep-dive-13 pickup: on in the build, a commented "0" line restores the old paths
  'LARP_CARD_BARRIERS',
  'LARP_DESC_TABLE_EPOCH',
  'LARP_ALTENTER_FIX',
  // larpcity PR #6873 logical-extent piece: on in the build, a commented "0" line restores the old clamp
  'LARP_DESC_REBIND',
  'LARP_DESC_SNAPSHOT_RELEASE',
  'LARP_FAST_TURN_MV',
  // larpcity PR #6862 pickup: on in the build, a commented "0" line restores the old unchecked resolve
  'LARP_RESOLVE_VALIDATE',
  // larpcity PR #6845 pickup: on in the build, a commented "0" line restores the old commit readings
  'LARP_COMMIT_LOAD_FAST',
  // larpcity PR #6784 pickup: on in the build, a commented "0" line restores the old refusal behaviour
  'LARP_COMMIT_LIMIT_SURVIVE',

  // larpcity PR #6858 pickup: on in the build, a commented 0 line restores the old publishing
  'LARP_SRV_REFUSAL_FIX',
  // larpcity PR #6864 pickup: on in the build, a commented "0" line restores giving the mode at once
  'LARP_REFLEX_RESET_DEFER',
  // deep-dive-13 ds1450: on in the build, a commented "0" line restores the old single-pass read
  'LARP_DSTORAGE_PRESSURE_RETRY',
  // larpcity PR #6868 pickup: on in the build, a commented "0" line restores the two-copy preparation
  'LARP_STARTUP_EXEC_IN_PLACE',
  // larpcity PR #6885 pickup: on in the build, a commented "0" line restores holding exited threads' slots
  'LARP_STAGE_SLOT_RECLAIM',
  // VODKA PR #2855 empty-set piece and PR #2874 pickup: on in the build, commented "0" lines restore queueing empty sets and recopying saved records
  'LARP_STAGE_EMPTY_SET_FAST',
  'LARP_CREATED_RECORD_SKIP',
  // larpcity PR #6875 pickup: on in the build, a commented "0" line restores the old removal report
  'LARP_TDR_ADVICE',
  // larpcity PR #6904 pickup: on in the build, a commented "0" line restores the in-process dump
  'LARP_CRASH_DUMP_OUT_OF_PROCESS',
  // larpcity PR #6897 pickup: on in the build, a commented "0" line restores the unguarded Reflex calls
  'LARP_REFLEX_STATE_GATE',
  // VODKA PR #2808 pickup: on in the build, a commented "0" line restores the old single 4K plane
  'LARP_FW_UI_PLANE',
  // deep-dive-13 impl-v2826: VODKA PR #2826 grouped cache writes and PR #2840 active wheel anchor; a commented "0" line restores each old path
  'LARP_DSTORAGE_GROUP_WRITES',
  'LARP_WHEEL_ANCHOR_ACTIVE',
  // larpcity PR #6901 pickup: on in the build, a commented "0" line restores the plain host commit
  'LARP_XMEM_LATE_COMMIT',
  'LARP_WINE_XMEM',
  'LARP_METAL_MESH_GUARD',
  'LARP_METAL_MESH_LINK',
  'LARP_METAL_MESH_REPLAY',
  'LARP_METAL_MESH_WEIGHTS',
  'LARP_METAL_TRIANGLE_WEIGHTS',
  'LARP_METAL_AUTO_RT',
  'LARP_METAL_VIEW_FILLS',
  'LARP_METAL_RGB32',
  'LARP_METAL_QUEUE_RECOVERY',
  'LARP_METAL_SHADER_INDEX',
  'LARP_METAL_SPLIT_UNKNOWN',
  'LARP_METAL_LOCK_RECOVERY',
  'LARP_METAL_VOLUME_READS',
  'LARP_METAL_UAV_SIZE',
  'LARP_METAL_SAMPLE_OFFSETS',
  'LARP_METAL_GRADIENTS',
  'LARP_METAL_GATHER',
  'LARP_METAL_ATOMIC_LOCKS',
  'LARP_METAL_LOCK_BALLOT',
  'LARP_WINE_HLSL',
  'LARP_ROSETTA_STORES',
  'LARP_WINE_TLS_UNLOAD',
  'LARP_ROSETTA_ZERO',
  'LARP_ROSETTA_CLWB',
  'LARP_ROSETTA_FOCUS',
  'LARP_ROSETTA_KEYS',
  'LARP_ROSETTA_SCROLL',
  'LARP_APPLE_HOME',
  'LARP_APPLE_PROFILES',
  'LARP_APPLE_REVIEW',
  'LARP_APPLE_HISTORY',
  'LARP_APPLE_PRESSURE',
  'LARP_APPLE_BUDGET',
  'LARP_CROSSOVER_BOTTLE',
  'LARP_WINE_PCM_FOLLOW',
  'LARP_WINE_SPATIAL_WAIT',
  'LARP_ROSETTA_AVX',
  'LARP_CROSSARCH_DETECT',
  // larpcity PR #6921 pickup: on in the build, a commented "0" line restores the old map drag-until-button-up
  'LARP_MAP_DRAG_RELEASE',
  // larpcity PR #6923 pickup: on in the build, a commented "0" line restores the old mouse-camera rule
  'LARP_MOUSE_CAMERA_STEADY',
  // VODKA PRs #2869/#2871 pickups: on in the build, a commented "0" line restores each old path
  'LARP_SAFECOPY_NT',
  'LARP_IDLE_KEY_POLL',
  // VODKA PR #2867 pickup: on in the build, a commented "0" line restores the locked spans path
  'LARP_WATCH_LOCKFREE',
  // layer v72: on by default, a "0" line turns it off
  'LARP_DS_LOW_BATTERY_PULSE',
  // layer v71: on by default, a "0" line turns it off
  'LARP_PSO_FIRST_BIND_LOCK',
]

test('an off-switch reads as its feature: on while the line is commented out', () => {
  const s = one('# $env:LARP_PHOTO = "0"  # ab-1215 (DILIH): photo mode (on by default; 0 = off)')
  const f = featureOf(s)
  const c = bool(f.control)
  assert.equal(f.label, 'Photo mode')
  assert.equal(c.inverted, true)
  // daily: the line is off, so photo mode is ON
  assert.equal(boolOn(c, s.eff), true)
  assert.equal(stateText(s, f, s.def), 'On')
  assert.equal(lineText(s.name, s.eff), 'LARP_PHOTO not set')
  // turning the feature off turns the line on, with 0
  const off = boolOp(s.name, c, false)
  assert.deepEqual(off, { name: 'LARP_PHOTO', on: true, val: '"0"' })
  const after = withEff(s, { on: true, val: off.val! })
  assert.equal(boolOn(c, after.eff), false)
  assert.equal(lineText(s.name, after.eff), 'LARP_PHOTO = 0')
  // and on again is the daily state: the line off (the backend then drops the override)
  assert.deepEqual(boolOp(s.name, c, true), { name: 'LARP_PHOTO', on: false })
})

test('an off-switch whose "0" line is active reads off, and its row says off', () => {
  const s = one('$env:LARP_TARGETED_BARRIERS = "0"  # OFF 12-13 (kit 6, LarpRTX): on = the game crashes ~18 s after start on this rig')
  const f = featureOf(s)
  const c = bool(f.control)
  assert.equal(c.inverted, true)
  assert.equal(boolOn(c, s.eff), false)
  assert.equal(stateText(s, f, s.def), 'Off')
  assert.equal(lineText(s.name, s.eff), 'LARP_TARGETED_BARRIERS = 0')
  // the row's line under it agrees with the script: not "On: ..."
  const im = explain(s.name, s.note, f.hint)
  assert.match(im.why, /^Off\b/)
  // commenting the line out is the build's own default: on
  assert.equal(boolOn(c, { on: false, val: '"0"' }), true)
  assert.deepEqual(boolOp(s.name, c, true), { name: 'LARP_TARGETED_BARRIERS', on: false })
})

test('reserved camera and photo keys keep priority over quick settings', () => {
  assert.equal(settingsKey('', '', ''), 'F10')
  assert.equal(settingsKey('F6','F8','F11'), 'F6')
  assert.equal(settingsKey(' f6 ',' f06 ',''), 'F10')
  assert.equal(settingsKey('f6','f10','F6'), null)
  assert.equal(settingsKey('f6','F6','f10'), null)
  assert.equal(settingsKey('f6','F8','F10'), 'F6')
  assert.equal(settingsKey('legacy','F10','F6'), 'F10')
})

test('the inverted switches are exactly the "0" lines of the script', () => {
  const got = Object.entries(META)
    .filter(([, m]) => m[3].kind === 'bool' && m[3].inverted)
    .map(([n]) => n)
  assert.deepEqual(got.sort(), [...INVERTED].sort())
  for (const name of INVERTED) {
    const c = bool(META[name][3])
    assert.equal(boolOn(c, { on: false, val: '"0"' }), true, name)
    assert.equal(boolOn(c, { on: true, val: '"0"' }), false, name)
    // a hand-made "1" on an off-switch still means on
    assert.equal(boolOn(c, { on: true, val: '"1"' }), true, name)
  }
})

test('a plain switch: feature on = line on', () => {
  const s = one('$env:LARP_HDR = "1"  # quality: HDR10 output when Windows HDR is on (remove for SDR)')
  const c = bool(featureOf(s).control)
  assert.equal(boolOn(c, s.eff), true)
  assert.deepEqual(boolOp(s.name, c, false), { name: 'LARP_HDR', on: false })
  assert.deepEqual(boolOp(s.name, c, true), { name: 'LARP_HDR', on: true, val: '"1"' })
  assert.equal(boolOn(c, { on: false, val: '"1"' }), false)
})

test('a switch whose comment names 0 as off gets "0", and both off states read as off', () => {
  const s = one('$env:LARP_WIDE_FILLS = "1"  # cpu: batch upload-memory fills (0 = one at a time)')
  const c = bool(featureOf(s).control)
  assert.equal(c.zeroOff, true)
  assert.deepEqual(boolOp(s.name, c, false), { name: 'LARP_WIDE_FILLS', on: true, val: '"0"' })
  assert.equal(boolOn(c, { on: true, val: '"0"' }), false)
  assert.equal(boolOn(c, { on: false, val: '"1"' }), false)
  assert.deepEqual(boolOp(s.name, c, true), { name: 'LARP_WIDE_FILLS', on: true, val: '"1"' })
})

test('shader compile threads default to Auto and preserve custom counts', () => {
  const s = one('# $env:LARP_PIPELINE_WORKERS = "4"  # Number of threads')
  const choices = choicesOf(s, featureOf(s).control)
  assert.deepEqual(choices.map(ch => ch.label), ['Auto', '1', '2', '4', '6', '8', '12', '16', '24'])
  assert.equal(choiceIndex(choices, s.eff), 0)
  assert.deepEqual(choiceOp(s.name, choices[0]), { name: s.name, on: false })
  assert.deepEqual(choiceOp(s.name, choices[8]), { name: s.name, on: true, val: '"24"' })
  const custom = one('$env:LARP_PIPELINE_WORKERS = "5"')
  const options = choicesOf(custom, featureOf(custom).control)
  assert.deepEqual(choiceOp(s.name, options[choiceIndex(options, custom.eff)]), { name: s.name, on: true, val: '"5"' })
})

test('enumerations: a pick is a line state, and the current state is always one of the picks', () => {
  const rt = one('$env:LARP_RAY_TRACING = "reduced"  # perf: shadows off (remove to restore medium shadows)')
  const f = featureOf(rt)
  let all = choicesOf(rt, f.control)
  assert.deepEqual(all.map(c => c.label), ['Lighter', 'Off', 'Full'])
  assert.equal(choiceIndex(all, rt.eff), 0)
  assert.deepEqual(choiceOp(rt.name, all[2]), { name: 'LARP_RAY_TRACING', on: false })
  assert.deepEqual(choiceOp(rt.name, all[1]), { name: 'LARP_RAY_TRACING', on: true, val: '"off"' })
  assert.deepEqual(choiceOp(rt.name, all[0]), { name: 'LARP_RAY_TRACING', on: true, val: '"reduced"' })
  assert.equal(stateText(rt, f, { on: false, val: '"reduced"' }), 'Full')
  // a value from a profile that the table does not name
  const odd = withEff(rt, { on: true, val: '"Ultra"' })
  all = choicesOf(odd, f.control)
  assert.equal(all.length, 4)
  assert.equal(all[choiceIndex(all, odd.eff)].label, 'Ultra')
  assert.deepEqual(choiceOp(odd.name, all[3]), { name: 'LARP_RAY_TRACING', on: true, val: '"Ultra"' })

  const pr = one('$env:LARP_PROMPTS = "live"  # ab-1215 (VODKA): prompts follow the device used last')
  all = choicesOf(pr, featureOf(pr).control)
  assert.deepEqual(all.map(c => c.label), ['Live', 'Auto', 'PlayStation', 'Xbox'])
  assert.equal(choiceIndex(all, { on: true, val: '"XBOX"' }), 3)
  // the line switched off is shown as its own state, not as one of the four
  const unsetPr = withEff(pr, { on: false, val: '"live"' })
  all = choicesOf(unsetPr, featureOf(unsetPr).control)
  assert.equal(all[choiceIndex(all, unsetPr.eff)].label, 'Not set')
})

test('FSR version choices round trip through enum ops', () => {
  const c = META.LARP_FSR_VERSION[3]
  assert.equal(c.kind, 'enum')
  const choices = (c as Extract<Control, { kind: 'enum' }>).choices
  assert.deepEqual(choices.map(x => x.label), ['Auto (newest)', 'FSR 3.x', 'FSR 3.1', 'FSR 4.0.2'])
  assert.deepEqual(choiceOp('LARP_FSR_VERSION', choices[0]), { name: 'LARP_FSR_VERSION', on: false })
  assert.deepEqual(choiceOp('LARP_FSR_VERSION', choices[1]), { name: 'LARP_FSR_VERSION', on: true, val: '"3"' })
  assert.deepEqual(choiceOp('LARP_FSR_VERSION', choices[2]), { name: 'LARP_FSR_VERSION', on: true, val: '"3.1"' })
  assert.deepEqual(choiceOp('LARP_FSR_VERSION', choices[3]), { name: 'LARP_FSR_VERSION', on: true, val: '"4.0.2"' })
  assert.ok(choices[3].warn && choices[3].warn.length > 0, 'the 4.0.2 pick warns it only applies where offered')
  // in the script the line is commented: daily is Auto; a chosen 4.0.2 reads as that pick
  const s = one('# $env:LARP_FSR_VERSION = "3.1"  # FSR path only')
  const f = featureOf(s)
  assert.equal(f.label, 'FSR version')
  const all = choicesOf(s, f.control)
  assert.equal(all[choiceIndex(all, s.def)].label, 'Auto (newest)')
  const on = withEff(s, { on: true, val: '"4.0.2"' })
  const allOn = choicesOf(on, f.control)
  assert.equal(allOn[choiceIndex(allOn, on.eff)].label, 'FSR 4.0.2')
})

test('FSR auto exposure off is the active value 0, never a commented line', () => {
  const c = META.LARP_FSR_AUTO_EXPOSURE[3]
  assert.equal(c.kind, 'enum')
  const choices = (c as Extract<Control, { kind: 'enum' }>).choices
  assert.deepEqual(choices.map(x => x.label), ['Off (fixed exposure)', 'Auto (title)'])
  assert.deepEqual(choiceOp('LARP_FSR_AUTO_EXPOSURE', choices[0]), { name: 'LARP_FSR_AUTO_EXPOSURE', on: true, val: '"0"' })
  assert.deepEqual(choiceOp('LARP_FSR_AUTO_EXPOSURE', choices[1]), { name: 'LARP_FSR_AUTO_EXPOSURE', on: false })
  const s = one('# $env:LARP_FSR_AUTO_EXPOSURE = "0"  # FSR path only')
  assert.equal(featureOf(s).label, 'FSR auto exposure')
  assert.equal(choicesOf(s, featureOf(s).control)[choiceIndex(choicesOf(s, featureOf(s).control), s.def)].label, 'Auto (title)')
  const off = withEff(s, { on: true, val: '"0"' })
  assert.equal(choicesOf(off, featureOf(off).control)[choiceIndex(choicesOf(off, featureOf(off).control), off.eff)].label, 'Off (fixed exposure)')
})

test('frame warp with FG: unset is On by default, Off writes an explicit 0', () => {
  const c = META.LARP_FRAME_WARP_WITH_FG[3]
  assert.equal(c.kind, 'enum')
  const choices = (c as Extract<Control, { kind: 'enum' }>).choices
  assert.deepEqual(choices.map(x => x.label), ['On', 'Off'])
  // unset (the commented line in the script) is the default-on state: picking On drops the line
  assert.deepEqual(choiceOp('LARP_FRAME_WARP_WITH_FG', choices[0]), { name: 'LARP_FRAME_WARP_WITH_FG', on: false })
  // Off is the rollback: an active 0 line, never a commented one
  assert.deepEqual(choiceOp('LARP_FRAME_WARP_WITH_FG', choices[1]), { name: 'LARP_FRAME_WARP_WITH_FG', on: true, val: '"0"' })
  const s = one('# $env:LARP_FRAME_WARP_WITH_FG = "0"  # roll back the FG combo (unset = runs alongside Streamline DLSS-G)')
  assert.equal(featureOf(s).label, 'Frame Warp with frame generation')
  assert.equal(choicesOf(s, featureOf(s).control)[choiceIndex(choicesOf(s, featureOf(s).control), s.def)].label, 'On')
  const off = withEff(s, { on: true, val: '"0"' })
  assert.equal(choicesOf(off, featureOf(off).control)[choiceIndex(choicesOf(off, featureOf(off).control), off.eff)].label, 'Off')
  assert.equal(stateText(off, featureOf(off), off.eff), 'Off')
  // the distortion field is on by default (tomk134 build 5): unset = On,
  // an active 0 line = Off, the old un-fielded warp
  const fc = META.LARP_FRAME_WARP_FG_FIELD[3] as Extract<Control, { kind: 'enum' }>
  assert.deepEqual(fc.choices.map(x => x.label), ['On', 'Off'])
  assert.deepEqual(choiceOp('LARP_FRAME_WARP_FG_FIELD', fc.choices[0]), { name: 'LARP_FRAME_WARP_FG_FIELD', on: false })
  assert.deepEqual(choiceOp('LARP_FRAME_WARP_FG_FIELD', fc.choices[1]), { name: 'LARP_FRAME_WARP_FG_FIELD', on: true, val: '"0"' })
  const fs = one('# $env:LARP_FRAME_WARP_FG_FIELD = "0"  # field on by default; 0 = old un-fielded warp')
  assert.equal(choicesOf(fs, featureOf(fs).control)[choiceIndex(choicesOf(fs, featureOf(fs).control), fs.def)].label, 'On')
  const foff = withEff(fs, { on: true, val: '"0"' })
  assert.equal(choicesOf(foff, featureOf(foff).control)[choiceIndex(choicesOf(foff, featureOf(foff).control), foff.eff)].label, 'Off')
  // warped DLSS-G inputs (VODKA PR #2746) are inverted the same way: unset is On
  // (warped camera depth/vectors/constants, no field), Off writes an explicit 0
  // (the old LARP_FRAME_WARP_FG_FIELD choice)
  const ac = META.LARP_FRAME_WARP_FG_ALIGN[3] as Extract<Control, { kind: 'enum' }>
  assert.deepEqual(ac.choices.map(x => x.label), ['On', 'Off'])
  assert.deepEqual(choiceOp('LARP_FRAME_WARP_FG_ALIGN', ac.choices[0]), { name: 'LARP_FRAME_WARP_FG_ALIGN', on: false })
  assert.deepEqual(choiceOp('LARP_FRAME_WARP_FG_ALIGN', ac.choices[1]), { name: 'LARP_FRAME_WARP_FG_ALIGN', on: true, val: '"0"' })
  const as = one('# $env:LARP_FRAME_WARP_FG_ALIGN = "0"  # warped inputs on by default; 0 = old field choice')
  assert.equal(featureOf(as).label, 'Frame Warp DLSS-G warped inputs')
  assert.equal(choicesOf(as, featureOf(as).control)[choiceIndex(choicesOf(as, featureOf(as).control), as.def)].label, 'On')
  const aoff = withEff(as, { on: true, val: '"0"' })
  assert.equal(choicesOf(aoff, featureOf(aoff).control)[choiceIndex(choicesOf(aoff, featureOf(aoff).control), aoff.eff)].label, 'Off')
  assert.equal(stateText(aoff, featureOf(aoff), aoff.eff), 'Off')
})

test('swap chain buffers use whole numbers on both generation paths', () => {
  const name = 'LARP_SL_BUFFERS'
  const c = META[name][3] as Extract<Control, { kind: 'number' }>
  assert.equal(c.kind, 'number')
  for (const [n, value] of [['0', '2'], ['2', '2'], ['4', '4'], ['8', '8'], ['12', '8']]) {
    assert.deepEqual(numberOp(name, c, n), { name, on: true, val: '"' + value + '"' })
  }
  for (const v of ['2.5', '6,25', '-1', 'NaN']) assert.equal(numberOp(name, c, v), null)
  assert.deepEqual(numberOp(name, c, ''), { name, on: false })
})

test('the frame wait accepts the same integral microseconds as the clock', () => {
  const name = 'LARP_FRAME_SPIN'
  const c = META[name][3] as Extract<Control, { kind: 'number' }>
  assert.equal(c.kind, 'number')
  for (const [input, value] of [['0', '0'], ['3', '100'], ['1500', '1500'], ['4000', '3000']]) {
    assert.deepEqual(numberOp(name, c, input), { name, on: true, val: '"' + value + '"' })
  }
  assert.equal(numberOp(name, c, '250.5'), null)
  assert.deepEqual(numberOp(name, c, ''), { name, on: false })
})

test('frame warp tuning: ORBIT/PITCH unset is 0, EDGE_PAD unset is 96', () => {
  for (const name of ['LARP_FRAME_WARP_ORBIT', 'LARP_FRAME_WARP_PITCH']) {
    const c = META[name][3] as Extract<Control, { kind: 'number' }>
    assert.equal(c.kind, 'number')
    assert.deepEqual([c.min, c.max, c.unset], [0, 1, '0'])
    assert.deepEqual(numberOp(name, c, '0'), { name, on: true, val: '"0"' })
    assert.deepEqual(numberOp(name, c, '0.5'), { name, on: true, val: '"0.5"' })
    assert.deepEqual(numberOp(name, c, '2'), { name, on: true, val: '"1"' })
    assert.deepEqual(numberOp(name, c, ''), { name, on: false })
    // a daily script with no line for it synthesizes the commented-line shape: off, val "1"
    const absent: SwitchView = { name, note: '', section: '', lines: [], def: { on: false, val: '"1"' }, eff: { on: false, val: '"1"' }, overridden: false }
    const f = featureOf(absent)
    assert.equal(f.known, true)
    assert.equal(numberShown(c, absent.def), '0')
    assert.equal(stateText(absent, f, absent.def), '0')
    const s = one('# $env:' + name + ' = "1"  # tuning')
    assert.equal(stateText(s, featureOf(s), s.def), '0')
  }
  const ec = META.LARP_FRAME_WARP_EDGE_PAD[3] as Extract<Control, { kind: 'number' }>
  assert.deepEqual([ec.min, ec.max, ec.step, ec.unset], [0, 256, 8, '96'])
  assert.deepEqual(numberOp('LARP_FRAME_WARP_EDGE_PAD', ec, '0'), { name: 'LARP_FRAME_WARP_EDGE_PAD', on: true, val: '"0"' })
  assert.deepEqual(numberOp('LARP_FRAME_WARP_EDGE_PAD', ec, '96'), { name: 'LARP_FRAME_WARP_EDGE_PAD', on: true, val: '"96"' })
  assert.deepEqual(numberOp('LARP_FRAME_WARP_EDGE_PAD', ec, ''), { name: 'LARP_FRAME_WARP_EDGE_PAD', on: false })
  const absent: SwitchView = { name: 'LARP_FRAME_WARP_EDGE_PAD', note: '', section: '', lines: [], def: { on: false, val: '"0"' }, eff: { on: false, val: '"0"' }, overridden: false }
  assert.equal(numberShown(ec, absent.def), '96')
  assert.equal(stateText(absent, featureOf(absent), absent.def), '96 px')
  const on = withEff(absent, { on: true, val: '"0"' })
  assert.equal(stateText(on, featureOf(on), on.eff), '0 px')
})

test('frame warp predictor: unset is Adaptive (v2), Legacy writes an explicit legacy', () => {
  const c = META.LARP_FRAME_WARP_PREDICTOR[3]
  assert.equal(c.kind, 'enum')
  const choices = (c as Extract<Control, { kind: 'enum' }>).choices
  assert.deepEqual(choices.map(x => x.label), ['Adaptive (v2)', 'Legacy'])
  assert.deepEqual(choiceOp('LARP_FRAME_WARP_PREDICTOR', choices[0]), { name: 'LARP_FRAME_WARP_PREDICTOR', on: false })
  assert.deepEqual(choiceOp('LARP_FRAME_WARP_PREDICTOR', choices[1]), { name: 'LARP_FRAME_WARP_PREDICTOR', on: true, val: '"legacy"' })
  const s = one('# $env:LARP_FRAME_WARP_PREDICTOR = "legacy"  # adaptive by default; legacy = exact old predictor')
  assert.equal(featureOf(s).label, 'Frame Warp predictor')
  assert.equal(choicesOf(s, featureOf(s).control)[choiceIndex(choicesOf(s, featureOf(s).control), s.def)].label, 'Adaptive (v2)')
  const legacy = withEff(s, { on: true, val: '"legacy"' })
  assert.equal(choicesOf(legacy, featureOf(legacy).control)[choiceIndex(choicesOf(legacy, featureOf(legacy).control), legacy.eff)].label, 'Legacy')
  assert.equal(stateText(legacy, featureOf(legacy), legacy.eff), 'Legacy')
  // a daily script with no line for it synthesizes the commented-line shape: off, val "legacy"
  const absent: SwitchView = { name: 'LARP_FRAME_WARP_PREDICTOR', note: '', section: '', lines: [], def: { on: false, val: '"legacy"' }, eff: { on: false, val: '"legacy"' }, overridden: false }
  assert.equal(featureOf(absent).known, true)
  assert.equal(stateText(absent, featureOf(absent), absent.def), 'Adaptive (v2)')
})

test('pad radius stays distinct from both the XInput and disabled presets', () => {
  const c = META.LARP_PAD_DEADZONE[3]
  assert.equal(c.kind, 'number')
  const edit = (s: string) => numberOp('LARP_PAD_DEADZONE', c, s)
  assert.equal(edit('0')?.val, '"0"')
  assert.equal(edit('0,09')?.val, '"0.09"')
  assert.equal(edit('0.90')?.val, '"0.9"')
  assert.equal(edit('0.95')?.val, '"0.9"')
  assert.equal(edit('1')?.val, '"1"')
  assert.equal(edit('90'), null)
})

test('FSR pre-exposure is a number clamped to its range', () => {
  const c = META.LARP_FSR_PRE_EXPOSURE[3]
  assert.equal(c.kind, 'number')
  const n = c as Extract<Control, { kind: 'number' }>
  assert.deepEqual([n.min, n.max, n.step, n.unset], [0.05, 4, 0.05, "Title's"])
  assert.deepEqual(numberOp('LARP_FSR_PRE_EXPOSURE', n, '0,25'), { name: 'LARP_FSR_PRE_EXPOSURE', on: true, val: '"0.25"' })
  assert.deepEqual(numberOp('LARP_FSR_PRE_EXPOSURE', n, '0'), { name: 'LARP_FSR_PRE_EXPOSURE', on: true, val: '"0.05"' })
  assert.deepEqual(numberOp('LARP_FSR_PRE_EXPOSURE', n, '5'), { name: 'LARP_FSR_PRE_EXPOSURE', on: true, val: '"4"' })
  assert.equal(numberOp('LARP_FSR_PRE_EXPOSURE', n, 'abc'), null)
  assert.deepEqual(numberOp('LARP_FSR_PRE_EXPOSURE', n, ''), { name: 'LARP_FSR_PRE_EXPOSURE', on: false })
})

test('numbers: range, unit, and what an empty field means', () => {
  const st = one('# $env:LARP_DS_TRIGGER_STRENGTH = "75"  # ab-1215 (DILIH): trigger strength in percent (100 = as the game asks)')
  const f = featureOf(st)
  assert.equal(f.control.kind, 'number')
  const c = f.control as Extract<Control, { kind: 'number' }>
  assert.deepEqual([c.min, c.max, c.unit, c.slider], [10, 100, '%', true])
  assert.equal(numberShown(c, st.eff), '100', 'line off: the slider sits at what the game uses')
  assert.equal(stateText(st, f, st.def), '100 %')
  assert.deepEqual(numberOp(st.name, c, '60'), { name: st.name, on: true, val: '"60"' })
  assert.deepEqual(numberOp(st.name, c, '5'), { name: st.name, on: true, val: '"10"' })
  assert.deepEqual(numberOp(st.name, c, '250'), { name: st.name, on: true, val: '"100"' })
  assert.deepEqual(numberOp(st.name, c, ''), { name: st.name, on: false })
  for (const bad of ['abc', '-5', '1e3', '$(x)', '7 %']) assert.equal(numberOp(st.name, c, bad), null, bad)

  const pw = META.LARP_HDR_PAPER_WHITE[3] as Extract<Control, { kind: 'number' }>
  assert.deepEqual([pw.min, pw.max, pw.unit], [80, 500, 'nits'])
  assert.equal(numberOp('LARP_HDR_PAPER_WHITE', pw, ''), null, 'no "unset" value: an empty field is refused')

  const sc = META.LARP_UPSCALER_SCALE[3] as Extract<Control, { kind: 'number' }>
  assert.deepEqual(numberOp('LARP_UPSCALER_SCALE', sc, '0,50'), { name: 'LARP_UPSCALER_SCALE', on: true, val: '"0.5"' })
})

test('text: typed text cannot break out of the script string', () => {
  assert.equal(quote(' info,a=debug '), '"info,a=debug"')
  assert.equal(quote('a"; Remove-Item x; "$env:X`n'), '"a; Remove-Item x; env:Xn"')
  const mon = META.LARP_MONITOR[3] as Extract<Control, { kind: 'text' }>
  assert.deepEqual(textOp('LARP_MONITOR', mon, '2'), { name: 'LARP_MONITOR', on: true, val: '"2"' })
  assert.deepEqual(textOp('LARP_MONITOR', mon, '  '), { name: 'LARP_MONITOR', on: false })
  const log = META.LARP_LOG[3] as Extract<Control, { kind: 'text' }>
  assert.equal(textOp('LARP_LOG', log, ''), null)
  assert.equal(showVal("Join-Path $bin 'dlss'"), 'bin\\dlss')
})

test('New follows the actual update and keeps known switches in their categories', () => {
  const sw = parse([
    '# --- ab-1300: later ---',
    '$env:LARP_HDR = "1"',
    '# $env:LARP_ANISOTROPY = "16"',
    '$env:LARP_HOLD_CLOCKS = "1"  # ab-1214',
  ].join('\n'))
  const filter = (names: string[]) => switchMatches(sw, '', false, true, new Set(names)).rows
  assert.deepEqual(filter([]), [])
  const [row] = filter(['LARP_ANISOTROPY'])
  assert.equal(row.f.group, 'picture')
  assert.equal(row.f.isNew, true)
  assert.deepEqual(filter(['LARP_HOLD_CLOCKS']).map(r => r.f.group), ['performance'])
  assert.deepEqual(filter([]), [], 'new flags clear on the next release even with cached metadata')
  assert.equal(featureOf(sw[0]).isNew, false)
})

test('a switch the table does not know: generic, marked new, never guessed past its comment', () => {
  const [plain, offSwitch, number, odd] = parse(
    [
      '$env:LARP_FUTURE_THING = "1"  # some day',
      '# $env:LARP_FUTURE_OFF = "0"  # the thing is on by default; 0 = off',
      '# $env:LARP_FUTURE_MB = "0"  # megabytes',
      '$env:LARP_FUTURE_MODE = "fast"',
    ].join('\n'),
  )
  for (const s of [plain, offSwitch, number, odd]) {
    const f = featureOf(s)
    assert.equal(f.known, false)
    assert.equal(f.isNew, true)
    assert.equal(f.group, 'new')
  }
  assert.equal(featureOf(plain).label, 'Future thing')
  assert.equal(featureOf(plain).hint, 'Some day')
  assert.deepEqual(featureOf(plain).control, { kind: 'bool' })
  assert.deepEqual(featureOf(offSwitch).control, { kind: 'bool', inverted: true })
  assert.equal(featureOf(number).control.kind, 'raw', 'a commented "0" without "off" in its comment is not guessed')
  assert.equal(featureOf(odd).control.kind, 'raw')
})

test('shader sets: lines, then folders without a line, warnings, and what easy mode lists', () => {
  const s = one(
    [
      "$env:LARP_SHADER_REPLACE = Join-Path $bin 'shader-replace-200'  # default",
      "# $env:LARP_SHADER_REPLACE = Join-Path $here 'shader-packs\\forks'  # fork pack",
      "# $env:LARP_SHADER_REPLACE = Join-Path $here 'shader-packs\\forks-oceanfix'",
    ].join('\n'),
  )
  const pack = (dir: string, about = '') => ({ dir, val: `Join-Path $here 'shader-packs\\${dir}'`, about })
  const packs = [pack('safe-guess'), pack('forks'), pack('grp-gi-lighting', 'the default set + 23 rewritten shaders'), pack('grp-post'), pack('narrow-try')]
  assert.equal(packDir(packs[2].val), 'grp-gi-lighting')
  assert.equal(packDir("Join-Path $bin 'shader-replace-200'"), '')

  const all = shaderOptions(s, packs)
  assert.deepEqual(
    all.map(o => [o.label, o.warn]),
    [
      ['Default', ''],
      ['Experimental: post', ''],
      ['Experimental: narrow try', ''],
      ['Experimental: gi lighting', 'Likely broken'],
      ['Forks', 'Broken indoors'],
      ['Oceanfix', 'Broken indoors'],
      ['Safe guess', 'Broken in game'],
    ],
    'a folder that is already a line is listed once',
  )
  assert.equal(all.filter(o => o.current).length, 1)
  assert.equal(all[0].current, true)
  assert.equal(all[3].tip, 'the default set + 23 rewritten shaders')
  assert.deepEqual(easyShaderOptions(all).map(o => o.easyLabel), ['Standard'])

  // the saved pick is a set easy mode does not list: it is still shown as the current one
  const onForks = withEff(s, { on: true, val: "Join-Path $here 'shader-packs\\forks'" })
  const easy = easyShaderOptions(shaderOptions(onForks, packs))
  assert.deepEqual(easy.map(o => [o.easyLabel, o.current]), [['Standard', false], ['Other: forks', true]])

  // a saved pick whose folder is gone and has no line stays listed too
  const gone = withEff(s, { on: true, val: "Join-Path $here 'shader-packs\\grp-mesh'" })
  const left = shaderOptions(gone, [])
  assert.deepEqual(left.filter(o => o.current).map(o => o.label), ['Experimental: mesh'])
  assert.deepEqual(easyShaderOptions(left).map(o => o.easyLabel), ['Standard', 'Test: mesh'])

  // the line switched off: nothing is current
  assert.equal(shaderOptions(withEff(s, { on: false, val: s.def.val }), packs).some(o => o.current), false)
})

test('the table: every entry has a group that exists and short words that start with a capital or a digit', () => {
  const ids = new Set(GROUPS.map(g => g.id))
  assert.equal(GROUPS[0].id, 'new')
  for (const [name, [label, home, hint]] of Object.entries(META)) {
    assert.ok(ids.has(home) && home !== 'new', `${name}: group ${home}`)
    assert.match(label, /^[A-Z0-9]/, `${name}: label starts with a capital`)
    assert.match(hint, /^[A-Z0-9"]/, `${name}: hint starts with a capital`)
    assert.ok(label.length <= 40 && hint.length <= 80, `${name}: short`)
    assert.ok(!/[\u2013\u2014]/.test(label + hint), `${name}: no dashes`)
  }
})

// ported from Causeway PR 10 (launcher/tests/features.test.ts). That test reads the repo's package
// script (package/play/bin/launch.ps1), which is not beside this launcher: synthetic lines in the
// same shape stand in for it here.
test('experimental multiplayer: one on/off switch, off in the script; co-op host or a code', () => {
  assert.deepEqual(META.LARP_NATIVE_MODS[3], { kind: 'bool', zeroOff: true })
  assert.equal(META.LARP_NATIVE_MODS[1], 'game')
  assert.deepEqual(META.LARP_MODS[3], { kind: 'path' })
  const script = parse(
    [
      '# $env:LARP_NATIVE_MODS = "1"  # experimental multiplayer (sixm). off = as always',
      '# $env:LARP_COOP = "host"  # co-op: host, or the invite code of a friend',
    ].join('\r\n'),
  )
  const sw = script.find(s => s.name === 'LARP_NATIVE_MODS')
  assert.ok(sw, 'the script has the line')
  const nat = { kind: 'bool' as const, zeroOff: true }
  assert.equal(boolOn(nat, sw.def), false, 'off by default: the game starts as always')
  assert.deepEqual(boolOp('LARP_NATIVE_MODS', nat, true), { name: 'LARP_NATIVE_MODS', on: true, val: '"1"' })
  // off writes an explicit 0: the game Settings row cannot turn multiplayer back on behind the launcher's back
  assert.deepEqual(boolOp('LARP_NATIVE_MODS', nat, false), { name: 'LARP_NATIVE_MODS', on: true, val: '"0"' })
  // co-op: a text field, off in the script; typed text cannot break out of the script string
  assert.deepEqual(META.LARP_COOP[3], { kind: 'text', unset: 'Off' })
  const coop = script.find(s => s.name === 'LARP_COOP')
  assert.ok(coop && !coop.def.on, 'co-op is off in the script')
  assert.equal(coopMode(coop.def), 'alone')
  assert.equal(coopMode({ on: true, val: '"host"' }), 'host')
  assert.equal(coopMode({ on: true, val: '"sixm-5nrh-cgnq-4tr4"' }), 'join')
  assert.deepEqual(textOp('LARP_COOP', { kind: 'text', unset: 'off' }, ' sixm-5nrh-cgnq-4tr4 '), { name: 'LARP_COOP', on: true, val: '"sixm-5nrh-cgnq-4tr4"' })
})

test('the invite code field: trimmed, one word, no quotes, at most 200 characters', () => {
  assert.equal(coopCode('  sixm-5nrh-cgnq-4tr4 '), 'sixm-5nrh-cgnq-4tr4')
  assert.equal(coopCode('203.0.113.7:30120'), '203.0.113.7:30120')
  for (const bad of ['', '   ', 'two words', 'a"b', "a'b", 'a`b', 'a$b', 'host', 'HOST', 'x'.repeat(201)]) {
    assert.equal(coopCode(bad), null, JSON.stringify(bad))
  }
  assert.equal(coopCode('x'.repeat(200)), 'x'.repeat(200))
})

test('the join field: invite shapes are accepted, everything else gets a reason', () => {
  for (const ok of ['sixm-5nrh-cgnq-4tr4', 'sixm-5nrh-cgnq-4tr4-9k2p', 'SIXM-5NRH-CGNQ-4TR4', '203.0.113.7:30120', 'example.com:30120', '[2001:db8::1]:30120', 'rejoin', 'REJOIN']) {
    assert.deepEqual(coopJoinCheck(ok), { ok: true, hint: '' }, ok)
  }
  assert.match(coopJoinCheck('').hint, /Paste/)
  assert.match(coopJoinCheck('host').hint, /Host button/)
  assert.match(coopJoinCheck('off').hint, /solo play/)
  assert.match(coopJoinCheck('two words').hint, /One word/)
  for (const invalid of ['sixm-u000-0000-0000', 'sixm-5nrh-cgnq-4tr4-iiii', 'example.com:0', 'example.com:65536']) {
    assert.equal(coopJoinCheck(invalid).ok, false, invalid)
  }
  assert.equal(coopJoinCheck('sixm-OiL1-0000-0000').ok, true)
  assert.match(coopJoinCheck('a"b').hint, /One word/)
  assert.match(coopJoinCheck('x'.repeat(201)).hint, /longer/)
  assert.match(coopJoinCheck('hello').hint, /sixm-xxxx-xxxx-xxxx-tttt/)
  assert.match(coopJoinCheck('example.com:99999').hint, /port/)
  assert.equal(coopJoinCheck('example.com:0').ok, false)
})

test('co-op status shown without the code, and blocked lines recognised', () => {
  assert.equal(coopStatusShown('co-op: hosting, server up. Invite code: sixm-abcd-efgh-jkmn-8092'), 'co-op: hosting, server up. Invite code below')
  assert.equal(coopStatusShown('co-op: joining sixm-abcd-efgh-jkmn once your game has loaded.'), 'co-op: joining the invite code once your game has loaded.')
  assert.equal(coopStatusBlocked('co-op: your friend is on a different build (theirs ab12, yours cd34)'), true)
  assert.equal(coopStatusBlocked('co-op: not hosting: the server did not start'), true)
  assert.equal(coopStatusBlocked("co-op: no friend's invite code to rejoin yet"), true)
  assert.equal(coopStatusBlocked('co-op: hosting, ready. Your friend can join now.'), false)
  assert.equal(coopStatusBlocked('co-op: joining sixm-abcd-efgh-jkmn once your game has loaded.'), false)
  assert.equal(coopStatusBlocked(null), false)
})

test('co-op help lines, crash countdown and the ready check notes', () => {
  const host = coopHelpLines('host').join(' ')
  assert.match(host, /UPnP/)
  assert.match(host, /UDP port 30120 \(UDP, not TCP\)/)
  assert.match(host, /public IPv4/)
  assert.match(host, /localhost:30120/)
  assert.match(host, /firewall/i)
  const join = coopHelpLines('join').join(' ')
  assert.match(join, /sixm-xxxx-xxxx-xxxx-tttt/)
  assert.match(join, /same Causeway release/)
  assert.deepEqual(coopHelpLines('alone'), [])
  assert.equal(coopCrashLeft(0), 15)
  assert.equal(coopCrashLeft(14), 1)
  assert.equal(coopCrashLeft(15), 0)
  assert.equal(coopCrashLeft(99), 0)
  const ready = 'build=ab12 (must match your friend\'s)\nsixm=installed (p11.196)\nDualSense=no SDL3.dll: sixm cannot read a DualSense\nfirewall=not allowed yet: PC setup can add it'
  assert.match(coopReadyNote(ready, true) ?? '', /Firewall:/)
  assert.match(coopReadyNote(ready, true) ?? '', /DualSense:/)
  assert.doesNotMatch(coopReadyNote(ready, false) ?? '', /Firewall:/)
  assert.equal(coopReadyNote('build=ab12\nsixm=installed (p11.196)\nfirewall=sixm-server allowed', true), null)
  assert.equal(coopReadyNote(null, true), null)
})

const LIVE = 'C:\\GTA6\\play\\bin\\launch-200-fix.ps1'
const RETIRED_LIVE = new Set(['LARP_CARD_RESERVE_MB', 'LARP_FINITE_BLOOM', 'LARP_SHARPEN_HDR_HIGHLIGHTS'])
test('the daily script on this machine: every switch is in the table', { skip: !existsSync(LIVE) && 'no daily script here' }, () => {
  const sw = parse(readFileSync(LIVE, 'utf8').replace(/^\uFEFF/, ''))
  const unknown = sw.filter(s => !featureOf(s).known && !RETIRED_LIVE.has(s.name)).map(s => s.name)
  assert.deepEqual(unknown, [], 'switches without a row of their own (they still show, as generic "new" rows)')
  for (const s of sw) {
    const f = featureOf(s)
    const c = f.control
    // the daily state must be expressible: a pick that is current, a number that parses
    if (c.kind === 'enum' || c.kind === 'variants') assert.ok(choiceIndex(choicesOf(s, c), s.def) >= 0, s.name)
    if (c.kind === 'number' && s.def.on) {
      assert.deepEqual(numberOp(s.name, c, numberShown(c, s.def)), { name: s.name, on: true, val: s.def.val }, `${s.name}: its daily value survives the field`)
    }
    if (c.kind === 'bool') {
      // every on/off switch of the script has only 0/1 lines; a "0" line means inverted or an explicit-zero (zeroOff) switch
      const vals = s.lines.map(l => l.val)
      assert.ok(vals.every(v => v === '"0"' || v === '"1"'), `${s.name}: ${vals}`)
      assert.ok(!vals.includes('"0"') || c.inverted || c.zeroOff || s.name === 'LARP_MENU', `${s.name}: only inverted or zeroOff switches have a "0" line`)
      // toggling to the daily state gives the daily line state back
      if (s.name === 'LARP_MENU') continue
      const back = boolOp(s.name, c, boolOn(c, s.def))
      if (c.zeroOff) assert.equal(boolOn(c, { on: back.on, val: back.val ?? '' }), boolOn(c, s.def), s.name)
      else assert.equal(back.on, s.def.on, s.name)
    }
    if (c.kind === 'path') assert.match(s.def.val, /^Join-Path/, s.name)
  }
})


test('every packaged switch is named in the player reference', () => {
  const file = (path: string) => readFileSync(new URL(path, import.meta.url), 'utf8').replace(/^\uFEFF/, '')
  const names = new Set(file('../../docs/switches.md').match(/\b[A-Z][A-Z0-9_]+\b/g))
  const shipped = parse(file('../../package/play/bin/launch.ps1'))
  assert.deepEqual(shipped.map(s => s.name).filter(name => !names.has(name)), [])
})

test('the shipped launch.ps1: its parsed switches are known, unique-labeled, tiered and their on/off round-trips', () => {
  const shipped = new URL('../../package/play/bin/launch.ps1', import.meta.url)
  const sw = parse(readFileSync(shipped, 'utf8').replace(/^\uFEFF/, ''))
  assert.ok(sw.length > 40, 'shipped script parsed')
  assert.deepEqual(sw.filter(s => !featureOf(s).known).map(s => s.name), [])
  const labels = new Map<string, string>()
  for (const s of sw) {
    const label = featureOf(s).label
    assert.ok(!labels.has(label), `duplicate switch label "${label}": ${labels.get(label)} and ${s.name}`)
    labels.set(label, s.name)
  }
  const defaultView = switchMatches(sw, '', false, false)
  const devView = switchMatches(sw, '', false, false, undefined, true)
  assert.ok(defaultView.playerTotal >= 65 && defaultView.playerTotal <= 95, `playerTotal=${defaultView.playerTotal}`)
  assert.equal(defaultView.rows.length, defaultView.playerTotal)
  assert.ok(defaultView.devHidden > 200, `devHidden=${defaultView.devHidden}`)
  assert.equal(devView.rows.length, sw.length)
  assert.equal(devView.devHidden, 0)
  // Search always finds dev switches even with showDev off.
  assert.equal(switchMatches(sw, 'LARP_RR_SANITIZE_COLOR', false, false).rows.length, 1)
  // Changed-only always surfaces overridden dev switches even with showDev off.
  const modified = sw.map(s => s.name === 'LARP_RR_SANITIZE_COLOR' ? { ...s, overridden: true } : s)
  assert.equal(switchMatches(modified, '', true, false).rows.length, 1)
  assert.ok(switchMatches(modified, '', false, false).rows.some(r => r.s.name === 'LARP_RR_SANITIZE_COLOR'))
  for (const s of sw) {
    const c = featureOf(s).control
    const advertised = /\b(on|off) (?:by default|in the script)\b/i.exec(featureOf(s).hint)
    if (advertised && c.kind === 'bool') {
      assert.equal(boolOn(c, s.def), advertised[1].toLowerCase() === 'on', s.name + ' advertised default')
    }
    if (advertised && c.kind === 'enum' && s.def.on && s.def.val !== '"0"') {
      assert.notEqual(advertised[1].toLowerCase(), 'off', s.name + ' is explicitly set by the script')
    }
    if (c.kind === 'enum' || c.kind === 'variants') assert.ok(choiceIndex(choicesOf(s, c), s.def) >= 0, s.name)
    if (c.kind === 'number' && s.def.on) {
      assert.deepEqual(numberOp(s.name, c, numberShown(c, s.def)), { name: s.name, on: true, val: s.def.val }, `${s.name}: value survives the field`)
    }
    if (c.kind === 'bool') {
      const vals = s.lines.map(l => l.val)
      assert.ok(vals.every(v => v === '"0"' || v === '"1"'), `${s.name}: ${vals}`)
      assert.ok(!vals.includes('"0"') || c.inverted || c.zeroOff, `${s.name}: zero line control`)
      const back = boolOp(s.name, c, boolOn(c, s.def))
      if (c.zeroOff) assert.equal(boolOn(c, { on: back.on, val: back.val ?? '' }), boolOn(c, s.def), s.name)
      else assert.equal(back.on, s.def.on, s.name)
    }
  }
})

const GRADES = ['good', 'meh', 'bad']
const plainOk = (name: string, im: ReturnType<typeof explain>) => {
  assert.ok(GRADES.includes(im.speed) && GRADES.includes(im.picture), `${name}: grades`)
  assert.ok(im.simple.length > 0 && im.simple.length <= 120, `${name}: one short plain sentence`)
  assert.match(im.simple, /^[A-Z0-9]/, `${name}: the plain sentence starts with a capital`)
  assert.ok(im.pictureText.length > 0 && im.detail.length > 0, `${name}: picture text and detail`)
  assert.ok(!/[\u2013\u2014]/.test(im.simple + im.detail + im.pictureText + im.why), `${name}: no dashes`)
}

test('each new layer switch since v46 has player advice independent of the script comment', () => {
  for (const release of layersWithNotes.filter(r => r.version >= 47)) {
    for (const k of release.addedSwitches ?? []) {
      assert.ok(Object.hasOwn(IMPACT, k), 'Add player advice for ' + k)
      assert.ok(explain(k, '').detail.length > 40, k)
    }
  }
})

test('the impact table: every entry has tags, a plain sentence and a detail', () => {
  for (const [name, im] of Object.entries(IMPACT)) plainOk(name, im)
  // a measured loss or a crash is red, an unmeasured switch is never green on speed by its comment alone
  assert.equal(IMPACT.LARP_JOIN_WAKE.speed, 'bad')
  assert.equal(IMPACT.LARP_DRAW_SCRATCH.speed, 'bad')
  assert.equal(explain('LARP_SOMETHING_NEW', 'cpu: a new idea').speed, 'meh')
  assert.equal(explain('LARP_SOMETHING_NEW', 'cpu: a new idea').fps, 'not measured')
  assert.equal(explain('LARP_X', 'A/B 2+2 runs: 34.3 vs 29.7 base fps').speed, 'good')
})

test('the FSR rows explain themselves plainly and say FSR path only', () => {
  for (const name of ['LARP_FSR_VERSION', 'LARP_FSR_AUTO_EXPOSURE', 'LARP_FSR_PRE_EXPOSURE']) {
    const im = explain(name, '', META[name][2])
    plainOk(name, im)
    assert.match(im.detail, /FSR path only/i, name)
    assert.match(im.detail, /not change FSR frame generation/i, name)
    assert.match(im.simple, /FSR/, name)
  }
})

test('the daily script on this machine: every switch explains itself', { skip: !existsSync(LIVE) && 'no daily script here' }, () => {
  const sw = parse(readFileSync(LIVE, 'utf8').replace(/^\uFEFF/, ''))
  assert.ok(sw.length > 0)
  for (const s of sw) plainOk(s.name, explain(s.name, s.note, featureOf(s).hint))
})

test('texture filtering is opt-in, the original choice removes the floor', () => {
  const s = one('# $env:LARP_ANISOTROPY = "16"')
  const choices = choicesOf(s, featureOf(s).control)
  assert.deepEqual(choices.map(c => c.label), ['2x', '4x', '8x', '16x', 'Original'])
  assert.equal(choices[choiceIndex(choices, s.def)].label, 'Original')
  assert.equal(choices[choiceIndex(choices, { on: true, val: '"8"' })].label, '8x')
  assert.equal(choices.at(-1)?.on, false)
})

test('switch search only reuses consecutive nonempty results for the same snapshot', () => {
  const catalog = parse('# $env:LARP_ANISOTROPY = "16"  # road detail\n$env:LARP_HDR = "1"')
  const query = (q: string) => switchMatches(catalog, q, false, false)
  const a = query('LARP_')
  assert.equal(a.rows.length, 2)
  assert.equal(sameNonemptyResults(query(''), a), false, 'opening closed groups')
  assert.equal(sameNonemptyResults(query('larp'), a), true)
  assert.equal(sameNonemptyResults(a, query('anisotropy')), false)
  assert.equal(sameNonemptyResults(query('ANISO'), query('  road  filtering  ')), true)
  assert.equal(sameNonemptyResults(query('no match 1'), query('no match 2')), false)
  assert.equal(sameNonemptyResults(a, switchMatches([...catalog].reverse(), 'larp', false, false)), false)
  assert.equal(sameNonemptyResults(a, switchMatches(structuredClone(catalog), 'larp', false, false)), false)
  const first = { ...catalog[0], overridden: true }
  assert.deepEqual(switchMatches([first, catalog[1]], 'LARP_', true, false).rows.map(r => r.s), [first])
})

test('the preview covers conditional assignments without evaluating the guard', () => {
  const rows = parse('if ($enabled) { $env:LARP_HDR = "1" }  # on request\n# if ($env:TEST) { $env:LARP_HDR = "0" }\nif ($a) { $env:LARP_FAKE = "1"; other }')
  assert.equal(rows.length, 1)
  assert.equal(rows[0].note, 'on request')
  assert.deepEqual(rows[0].def, { on: true, val: '"1"' })
  assert.deepEqual(rows[0].lines.map(l => l.off), [false, true])
})

test('shipped shaders use one automatic fallback and a distinct explicit opt-out', () => {
  const shipped = new URL('../../package/play/bin/launch.ps1', import.meta.url)
  const sw = parse(readFileSync(shipped, 'utf8')).find(s => s.name === 'LARP_SHADER_REPLACE')!
  assert.ok(sw.shaderAuto)
  assert.match(sw.def.val, /shader-replace-200/)
  const options = shaderOptions(sw, [])
  assert.deepEqual(options.map(o => [o.label, o.current]), [['Automatic', true], ['Translator only', false]])
  const optedOut = withEff(sw, { on: true, val: '"0"' })
  assert.equal(shaderOptions(optedOut, []).find(o => o.current)?.label, 'Translator only')
  assert.deepEqual(easyShaderOptions(shaderOptions(optedOut, [])).map(o => o.easyLabel), ['Automatic', 'Translator only'])
  const custom = parse('$env:LARP_SHADER_REPLACE = "1"\n$env:LARP_SHADER_REPLACE = "0"')[0]
  assert.equal(custom.shaderAuto, false)
  assert.equal(custom.def.val, '"0"')
})
