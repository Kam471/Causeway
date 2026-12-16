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
  assert.equal(layerRelease(46), undefined)
  assert.equal(layerRelease(45)?.version, 45)
  assert.equal(layerRelease(44)?.version, 44)
})

test('card label is short and names the build', () => {
  assert.match(layerLabel(LAYER_RELEASES[0]), /^Layer v45: /)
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
