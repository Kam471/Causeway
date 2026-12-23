// Layer changelog data and build parsing: node --test tests/ (Node strips the types).

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { LAYER_RELEASES, layerBuildNumber, layerLabel, layerNewsFor, layerRelease, layerSummaryLines } from '../src/layer-changelog.ts'

test('parses the installed build marker, with or without the v', () => {
  assert.equal(layerBuildNumber('v29 1ec1db1169d39004'), 29)
  assert.equal(layerBuildNumber('v17'), 17)
  assert.equal(layerBuildNumber('28 291cb54e'), 28)
  assert.equal(layerBuildNumber('latest (12-15 09:20)'), null)
  assert.equal(layerBuildNumber(''), null)
  assert.equal(layerBuildNumber(null), null)
})

test('has one newest-first entry per build and no duplicate versions', () => {
  const versions = LAYER_RELEASES.map(r => r.version)
  assert.equal(new Set(versions).size, versions.length)
  assert.deepEqual(versions, [...versions].sort((a, b) => b - a))
  for (const r of LAYER_RELEASES) {
    assert.ok(r.name.length > 3, r.name)
    assert.ok(r.summary.length > 10, r.summary)
    assert.ok(r.groups.length > 0, r.name)
    for (const g of r.groups) {
      assert.ok(g.title.length > 2, g.title)
      assert.ok(g.items.length > 0, g.title)
      for (const i of g.items) assert.ok(i.length > 10, i)
    }
  }
})

test('selects the installed release and the requested number of older ones', () => {
  const pacing = layerNewsFor('v46 example', 2)
  assert.equal(pacing.current?.version, 46)
  assert.ok(pacing.current?.addedSwitches?.includes('LARP_COOP_SESSION'))
  assert.ok(pacing.current?.groups.some(g => g.title === 'Co-op'))
  assert.deepEqual(pacing.previous.map(r => r.version), [45, 44])
  const newest = layerNewsFor('v45 0badcafe', 2)
  assert.equal(newest.current?.version, 45)
  assert.deepEqual(newest.previous.map(r => r.version), [44, 43])
  const news = layerNewsFor('v44 0badcafe', 2)
  assert.equal(news.current?.version, 44)
  assert.deepEqual(news.previous.map(r => r.version), [43, 42])
  const older43 = layerNewsFor('v43 0badcafe', 2)
  assert.equal(older43.current?.version, 43)
  assert.deepEqual(older43.previous.map(r => r.version), [42, 41])
  const older42 = layerNewsFor('v42 0badcafe', 2)
  assert.equal(older42.current?.version, 42)
  assert.deepEqual(older42.previous.map(r => r.version), [41, 40])
  const older41 = layerNewsFor('v41 0badcafe', 2)
  assert.equal(older41.current?.version, 41)
  assert.deepEqual(older41.previous.map(r => r.version), [40, 39])
  const older40 = layerNewsFor('v40 0badcafe', 2)
  assert.equal(older40.current?.version, 40)
  assert.deepEqual(older40.previous.map(r => r.version), [39, 38])
  const older39 = layerNewsFor('v39 0badcafe', 2)
  assert.equal(older39.current?.version, 39)
  assert.deepEqual(older39.previous.map(r => r.version), [38, 37])
  const older38 = layerNewsFor('v38 0badcafe', 2)
  assert.equal(older38.current?.version, 38)
  assert.deepEqual(older38.previous.map(r => r.version), [37, 36])
  const older37 = layerNewsFor('v37 0badcafe', 2)
  assert.equal(older37.current?.version, 37)
  assert.deepEqual(older37.previous.map(r => r.version), [36, 35])
  const older36 = layerNewsFor('v36 0badcafe', 2)
  assert.equal(older36.current?.version, 36)
  assert.deepEqual(older36.previous.map(r => r.version), [35, 34])
  const older35 = layerNewsFor('v35 0badcafe', 2)
  assert.equal(older35.current?.version, 35)
  assert.deepEqual(older35.previous.map(r => r.version), [34, 33])
  const older34 = layerNewsFor('v34 0badcafe', 2)
  assert.equal(older34.current?.version, 34)
  assert.deepEqual(older34.previous.map(r => r.version), [33, 32])
  const older33 = layerNewsFor('v33 0badcafe', 2)
  assert.equal(older33.current?.version, 33)
  assert.deepEqual(older33.previous.map(r => r.version), [32, 31])
  const older32 = layerNewsFor('v32 42024e72', 2)
  assert.equal(older32.current?.version, 32)
  assert.deepEqual(older32.previous.map(r => r.version), [31, 30])
  const older = layerNewsFor('v29 1ec1db11', 2)
  assert.equal(older.current?.version, 29)
  assert.deepEqual(older.previous.map(r => r.version), [28, 27])
  assert.deepEqual(layerNewsFor('v1', 2), { current: null, previous: [] })
  assert.deepEqual(layerNewsFor(null), { current: null, previous: [] })
  assert.equal(layerRelease(75), undefined)
  assert.deepEqual(layerRelease(74)?.addedSwitches, [
    'LARP_OPT_CFG_CLEAN',
    'LARP_OPT_SELECT_TREE',
    'LARP_OPT_DEDUP_BARRIERS',
    'LARP_OPT_HOIST_HANDLES',
    'LARP_MESH_FOLD',
  ])
  assert.deepEqual(layerNewsFor('v74', 2).previous.map(r => r.version), [73, 72])
  assert.deepEqual(layerRelease(73)?.addedSwitches, [
    'LARP_PRELUDE_COPIES',
    'LARP_GLOBAL_TABLE_STRIPES',
  ])
  assert.deepEqual(layerNewsFor('v73', 2).previous.map(r => r.version), [72, 71])
  assert.deepEqual(layerRelease(72)?.addedSwitches, [
    'LARP_GPU_COUNTERS',
    'LARP_DS_BT_BUFFER_MS',
    'LARP_DS_BT_MIN_RATE',
    'LARP_DS_RUMBLE_SYNTH',
    'LARP_DS_LOW_BATTERY_PULSE',
    'LARP_DS_IDLE_MINUTES',
  ])
  assert.deepEqual(layerNewsFor('v72', 2).previous.map(r => r.version), [71, 70])
  assert.deepEqual(layerRelease(71)?.addedSwitches, ['LARP_TITLE_PRIORITY_MAX'])
  assert.deepEqual(layerNewsFor('v71', 2).previous.map(r => r.version), [70, 69])
  assert.equal(layerRelease(70)?.addedSwitches?.length, 12)
  assert.ok(layerRelease(70)?.addedSwitches?.includes('LARP_LOAD_VEC'))
  assert.ok(layerRelease(70)?.addedSwitches?.includes('LARP_BUFFER_RADIX'))
  assert.ok(layerRelease(70)?.addedSwitches?.includes('LARP_HDR_AUTO'))
  assert.deepEqual(layerNewsFor('v70', 2).previous.map(r => r.version), [69, 68])
  assert.equal(layerRelease(69)?.addedSwitches?.length, 13)
  assert.ok(layerRelease(69)?.addedSwitches?.includes('LARP_VRAM_TRIM'))
  assert.ok(layerRelease(69)?.addedSwitches?.includes('LARP_MID_TIER_COMPACT'))
  assert.deepEqual(layerNewsFor('v69', 2).previous.map(r => r.version), [68, 67])
  assert.equal(layerRelease(68)?.addedSwitches?.length, 3)
  assert.ok(layerRelease(68)?.addedSwitches?.includes('LARP_DLSS_RR_MASK'))
  assert.deepEqual(layerNewsFor('v68', 2).previous.map(r => r.version), [67, 66])
  assert.equal(layerRelease(67)?.addedSwitches?.length, 6)
  assert.ok(layerRelease(67)?.addedSwitches?.includes('LARP_FULL_REFLECTIONS'))
  assert.deepEqual(layerNewsFor('v67', 2).previous.map(r => r.version), [66, 65])
  assert.equal(layerRelease(66)?.addedSwitches, undefined)
  assert.deepEqual(layerNewsFor('v66', 2).previous.map(r => r.version), [65, 64])
  assert.equal(layerRelease(65)?.addedSwitches, undefined)
  assert.deepEqual(layerNewsFor('v65', 2).previous.map(r => r.version), [64, 63])
  assert.equal(layerRelease(64)?.addedSwitches?.length, 68)
  assert.ok(layerRelease(64)?.addedSwitches?.includes('LARP_MFG_BUILTIN'))
  assert.deepEqual(layerNewsFor('v64', 2).previous.map(r => r.version), [63, 62])
  assert.equal(layerRelease(63)?.addedSwitches, undefined)
  assert.deepEqual(layerNewsFor('v63', 2).previous.map(r => r.version), [62, 61])
  assert.deepEqual(layerRelease(62)?.addedSwitches, ['LARP_BARRIER_COMPUTE_WRITES', 'LARP_REFLEX_SLEEP_GUARD', 'LARP_RT_SHORT_SCRATCH'])
  assert.deepEqual(layerNewsFor('v62', 2).previous.map(r => r.version), [61, 60])
  assert.deepEqual(layerRelease(61)?.addedSwitches, ['LARP_D16_BIAS'])
  assert.deepEqual(layerNewsFor('v61', 2).previous.map(r => r.version), [60, 59])
  assert.deepEqual(layerRelease(60)?.addedSwitches, ['LARP_DESC_READ_YIELD', 'LARP_REFLEX_FIRST_FLIP', 'LARP_XMEM_STALE_RESERVATIONS'])
  assert.deepEqual(layerNewsFor('v60', 2).previous.map(r => r.version), [59, 58])
  assert.deepEqual(layerRelease(59)?.addedSwitches, ['LARP_ALIAS_LET_GO'])
  assert.deepEqual(layerNewsFor('v59', 2).previous.map(r => r.version), [58, 57])
  assert.deepEqual(layerRelease(58)?.addedSwitches, ['LARP_ALIAS_SYNC', 'LARP_FG_RESET_KEPT', 'LARP_PAGER_SMALL_BUDGETS', 'LARP_MVFG_GRID_SCALE', 'LARP_DEFER_UPSCALER_RESET'])
  assert.deepEqual(layerNewsFor('v58', 2).previous.map(r => r.version), [57, 56])
  assert.deepEqual(layerRelease(57)?.addedSwitches, ['LARP_F10_SETTLE', 'LARP_MAP_KEYS', 'LARP_PANEL_SECONDS'])
  assert.deepEqual(layerNewsFor('v57', 2).previous.map(r => r.version), [56, 55])
  assert.deepEqual(layerRelease(56)?.addedSwitches, ['LARP_F10_ORDER', 'LARP_DS_RELEASE_RETRY', 'LARP_PANEL_PACING', 'LARP_MENU_SHORTCUT', 'LARP_SHORT_SPIN', 'LARP_DS_NOTCH', 'LARP_SAMPLER_FILL', 'LARP_WHEEL_RELEASE', 'LARP_PAD_POLL_MS', 'LARP_WARM_SESSION', 'LARP_PANEL_SENSORS', 'LARP_WINDOW_REPORT'])
  assert.deepEqual(layerNewsFor('v56', 2).previous.map(r=>r.version), [55, 54])
  assert.deepEqual(layerNewsFor('v55', 2).previous.map(r => r.version), [54, 53])
  assert.deepEqual(layerRelease(55)?.addedSwitches, ['LARP_FENCE_TARGET', 'LARP_URGENT_READS', 'LARP_STREAMED_RANGES', 'LARP_UPLOAD_CURSOR', 'LARP_SHADOW_EDGES', 'LARP_NGX_OVERLAP', 'LARP_PAD_TUNE', 'LARP_PAD_FACE', 'LARP_DPAD_KEYS', 'LARP_PAD_VIBRATION', 'LARP_KEY_PROMPTS', 'LARP_WC_CHARGES', 'LARP_HISTORY_BOM'])
  assert.deepEqual(layerNewsFor('v54', 2).previous.map(r => r.version), [53, 52])
  assert.deepEqual(layerRelease(54)?.addedSwitches, ['LARP_ALIAS_SWEEP', 'LARP_NGX_HANDOFF', 'LARP_PRESENT_GAPS', 'LARP_SCALE_NAMES', 'LARP_CRASH_RECORD', 'LARP_REFLEX_SLEEP'])
  assert.deepEqual(layerNewsFor('v53', 2).previous.map(r => r.version), [52, 51])
  assert.deepEqual(layerRelease(53)?.addedSwitches, ['LARP_PAGING_SHED', 'LARP_TRIGGER_KEYS', 'LARP_GAS_RISE_MS'])
  assert.deepEqual(layerNewsFor('v52', 2).previous.map(r => r.version), [51, 50])
  for (let n = 47; n <= 74; n++) assert.equal(layerRelease(n)?.version, n)
  assert.equal(layerRelease(46)?.version, 46)
  assert.equal(layerRelease(45)?.version, 45)
  assert.equal(layerRelease(44)?.version, 44)
})

test('card label is short and names the build', () => {
  assert.match(layerLabel(LAYER_RELEASES[0]), /^Layer v74: /)
})

test('summary lines lead with the summary, stay capped, and tolerate no release', () => {
  const lines = layerSummaryLines(LAYER_RELEASES[0])
  const total = 1 + LAYER_RELEASES[0].groups.reduce((n, g) => n + g.items.length, 0)
  assert.equal(lines.length, Math.min(4, total))
  assert.equal(lines[0], LAYER_RELEASES[0].summary)
  assert.equal(lines[1], LAYER_RELEASES[0].groups[0].items[0])
  assert.equal(layerSummaryLines(LAYER_RELEASES[0], 2).length, 2)
  assert.deepEqual(layerSummaryLines(null), [])
  assert.deepEqual(layerSummaryLines(undefined), [])
})
