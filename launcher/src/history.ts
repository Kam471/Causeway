// Recent sessions / trends: pure formatting over the backend's session_history
// (src-tauri/src/recap.rs, built on the shared recap parser). No DOM and no Tauri here, so
// node --test can check it. Rows show only what the log actually said; copy text goes
// through wins.redact so user paths, friend codes and invite codes never leave the launcher.

import { healthLine } from './run-health.ts'
import { formatDuration, formatWhen } from './recap.ts'
import type { SessionRecap } from './recap.ts'
import { memoryTrailLine } from './memory-trail.ts'
import { redact } from './wins.ts'

/** the backend's history answer, field for field (serde camelCase) */
export interface SessionHistory {
  sessions: SessionRecap[]
  scanned: number
  skipped: number
}

/** localStorage key for the collapsed preference (read/written by main.ts via its flag helpers) */
export const HISTORY_COLLAPSED_KEY = 'causeway.historyCollapsed'

/** the stored collapse preference; anything but '1' means expanded (the card shows rows first) */
export function historyCollapsedFrom(raw: string | null | undefined): boolean {
  return raw === '1'
}

/** which of the history card's three faces to show (pure, so the failed face is testable) */
export type HistoryCardState = 'loading' | 'failed' | 'ready'

export function historyCardState(history: SessionHistory | null, failed: boolean): HistoryCardState {
  if (history) return 'ready'
  return failed ? 'failed' : 'loading'
}

/** how many sessions the card lists (the backend may return up to 12; the card shows the newest few) */
export const HISTORY_ROWS_SHOWN = 8

export function visibleHistory(sessions: SessionRecap[], max = HISTORY_ROWS_SHOWN): SessionRecap[] {
  return sessions.slice(0, Math.max(0, max))
}

/** clean/error wording shared by a row; the detail text spells the rest out.
 * A session still being written (the game is running) is not "Interrupted": its log
 * simply has no ending yet, so it reads "This session so far" like the recap card. */
export function historyOutcome(r: SessionRecap, inProgress = false): { label: string; tone: 'ok' | 'bad' | 'warn' | 'muted' } {
  if (inProgress) return { label: 'This session so far', tone: 'warn' }
  if (r.partial) return { label: 'Partial log', tone: 'muted' }
  if (r.outcome === 'clean') return { label: 'Clean', tone: 'ok' }
  if (r.outcome === 'error') return { label: 'Error', tone: 'bad' }
  if (r.outcome === 'interrupted') return { label: 'Interrupted', tone: 'warn' }
  return { label: 'Unknown', tone: 'muted' }
}

/** Copy history is only enabled with real sessions in hand: the loading/failed faces
 * (history null) and an empty ready history have nothing to copy */
export function historyCanCopy(history: SessionHistory | null): boolean {
  return !!history?.sessions.length
}

export interface HistoryRow {
  when: string
  duration: string
  outcomeLabel: string
  outcomeTone: 'ok' | 'bad' | 'warn' | 'muted'
  fpsText: string
  fgText: string
  result39: number
  rrFallbacks: number
  hitches: number
}

/** the compact one-line facts for a history row, only for what the log actually said */
export function historyRow(r: SessionRecap, inProgress = false): HistoryRow {
  const o = historyOutcome(r, inProgress)
  return {
    when: formatWhen(r.started),
    duration: formatDuration(r.seconds),
    outcomeLabel: o.label,
    outcomeTone: o.tone,
    fpsText: r.fpsMedian != null ? `${Math.round(r.fpsMedian)} fps base` : 'no base fps logged',
    fgText: r.fgPresentedEachLast != null ? `FG ${r.fgPresentedEachLast}/present` : 'FG not logged',
    result39: r.fgResult39Episodes,
    rrFallbacks: r.rrFallbacks,
    hitches: r.hitches,
  }
}

export interface Sparkline {
  /** "x,y x,y ..." polyline points, oldest first */
  points: string
  /** the base-fps medians plotted, oldest first */
  values: number[]
  width: number
  height: number
  min: number
  max: number
}

/**
 * Base-fps (median) sparkline over the sessions, oldest first (the backend sends newest
 * first). Null until at least two sessions logged a median — one point is not a trend.
 * A flat series sits on the midline instead of dividing by a zero range.
 */
export function sparkline(
  sessions: SessionRecap[],
  width = 120,
  height = 28,
  pad = 3,
): Sparkline | null {
  const values = [...sessions]
    .reverse()
    .map(r => r.fpsMedian)
    .filter((v): v is number => v != null && Number.isFinite(v) && v > 0)
  if (values.length < 2) return null
  const min = Math.min(...values)
  const max = Math.max(...values)
  const range = max - min
  const innerW = Math.max(0, width - pad * 2)
  const innerH = Math.max(0, height - pad * 2)
  const pts = values.map((v, i) => {
    const x = pad + (values.length === 1 ? 0 : (i * innerW) / (values.length - 1))
    const y = range === 0 ? height / 2 : height - pad - ((v - min) / range) * innerH
    return `${x.toFixed(1)},${y.toFixed(1)}`
  })
  return { points: pts.join(' '), values, width, height, min, max }
}

/**
 * The expanded detail for one session, as plain lines. Deliberately no first-error free
 * text: history never carries log lines that could hold a user path (the backend clears
 * them too); counts and settings are enough here.
 */
export function historyDetailLines(r: SessionRecap, inProgress = false): string[] {
  const o = historyOutcome(r, inProgress)
  const head = [formatWhen(r.started) || 'unknown time', formatDuration(r.seconds), o.label.toLowerCase()]
  if (r.sourceName) head.push(r.sourceName)
  const out: string[] = [head.join(' · ')]
  const settings: string[] = []
  if (r.resolution) settings.push(`resolution ${r.resolution}`)
  if (r.upscaler) settings.push(`upscaler ${r.upscaler}${r.upscalerScale ? ` @ ${r.upscalerScale}` : ''}`)
  if (r.hdr) settings.push(`HDR ${r.hdr}`)
  if (r.rayTracing) settings.push(`ray tracing ${r.rayTracing}`)
  if (settings.length) out.push(settings.join(' · '))
  if (r.fpsMedian != null) out.push(`Base fps: median ${Math.round(r.fpsMedian)}${r.fpsLow != null ? `, low ${Math.round(r.fpsLow)}` : ''} (before frame generation)`)
  else out.push('Base fps: not logged')
  if (r.fgPresentedEachLast != null) out.push(`Frame generation: ${r.fgPresentedEachLast} presented each (last; max ${r.fgPresentedEachMax ?? r.fgPresentedEachLast})`)
  if (r.fgResult39Lines > 0) out.push(`Result-39 pauses: ${r.fgResult39Episodes} episode(s), ${r.fgResult39Lines} log line(s), ${r.fgPausedLines} pause line(s)`)
  if (r.frameWarpWarped > 0 || r.warpOrbit != null || r.warpStickPitch != null || r.warpEdgePad != null || r.distortionField !== 'not_seen') {
    if (r.frameWarpWarped > 0) out.push(`Frame Warp: ${r.frameWarpWarped.toLocaleString('en')} warped`)
    const tune: string[] = []
    if (r.warpOrbit != null) tune.push(`orbit ${r.warpOrbit}`)
    if (r.warpStickPitch != null) tune.push(`stick pitch ${r.warpStickPitch}`)
    if (r.warpEdgePad != null) tune.push(`edge pad ${r.warpEdgePad}`)
    if (tune.length) out.push(`Camera tuning: ${tune.join(' · ')}`)
    out.push(`Distortion field: ${r.distortionField === 'not_seen' ? 'not in the log' : r.distortionField}`)
  }
  if (r.rrFallbacks > 0) out.push(`Ray Reconstruction fell back to Super Resolution: ${r.rrFallbacks} time(s)`)
  if (r.hitches > 0) out.push(`Hitches: ${r.hitches}`)
  if (r.errors > 0 || r.warns > 0) out.push(`Errors: ${r.errors} · warnings: ${r.warns}`)
  return out
}

function copyBlock(r: SessionRecap, live = false): string {
  const lines = historyDetailLines(r, live)
  const memory = memoryTrailLine(r.memoryTrail)
  if (memory) lines.push(memory)
  if (r.perf) lines.push(healthLine(r.perf, r.frameCap))
  return lines.join('\n')
}

/** one session's detail as a single text block (lines joined, path-scrubbed) */
export function historyDetailText(r: SessionRecap, secrets: string[] = []): string {
  return redact(copyBlock(r), secrets)
}

/**
 * The "Copy history" text: newest first, one block per session, through wins.redact so
 * user paths, friend codes and invite codes never appear. Secrets are the caller's
 * reportSecrets() (nicknames, friend codes, invite codes), as in the support report.
 */
export function historyCopyText(sessions: SessionRecap[], secrets: string[] = [], inProgressFirst = false): string {
  if (!sessions.length) return redact('Recent sessions: no readable session logs yet.\n', secrets)
  const blocks = sessions.map((r, i) => copyBlock(r, inProgressFirst && i === 0))
  return redact('Recent sessions (newest first)\n\n' + blocks.join('\n\n') + '\n', secrets)
}
