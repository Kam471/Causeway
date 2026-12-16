// Last-session recap: pure formatting and plain-language hints over the backend's typed recap
// (src-tauri/src/recap.rs). No DOM and no Tauri here, so node --test can check it.

import { redact } from './wins.ts'

/** the backend's last-session recap, field for field (serde camelCase) */
export interface SessionRecap {
  sourceName: string
  exists: boolean
  started: string
  ended: string
  seconds: number
  outcome: 'clean' | 'error' | 'interrupted' | 'unknown' | string
  cleanEnd: boolean
  errors: number
  warns: number
  firstError: string
  lines: number
  resolution: string
  upscaler: string
  upscalerScale: string
  hdr: string
  rayTracing: string
  fpsMedian: number | null
  fpsLow: number | null
  fpsSamples?: number
  fpsTrace?: number[]
  longestHitchMs?: number | null
  severeHitches?: number
  fgPresentedEachLast: number | null
  fgPresentedEachMax: number | null
  fgResult39Lines: number
  fgResult39Episodes: number
  fgPausedLines: number
  frameWarpWarped: number
  warpOrbit: number | null
  warpStickPitch: number | null
  warpEdgePad: number | null
  distortionField: 'unavailable' | 'mentioned' | 'not_seen' | string
  distortionLines: number
  rrFallbacks: number
  hitches: number
}

export interface RecapHint {
  tone: 'ok' | 'warn' | 'bad' | 'info'
  text: string
}

/** one-click fix under a hint; main.ts runs it only when the button is clicked (never silently) */
export type RecapFixKind = 'fg-ngx' | 'open-switches' | 'open-tab'

export interface RecapFix {
  id: string
  label: string
  kind: RecapFixKind
  /** open-switches: the switches-page search that lists the rows (a name substring matches its family) */
  search?: string
  /** open-tab: the page to open */
  tab?: string
  /** shown as the button's tooltip: the exact rollback, where one exists */
  note?: string
}

/** result-39 episodes at or after this earn the "kept refusing" hint */
export const RESULT39_EPISODE_HINT = 2
/** long frames (hitches) at or after this earn a hint; at HitchBadHint it turns bad */
export const HITCH_HINT = 5
export const HITCH_BAD_HINT = 20

/** Keep the five and twenty event minimums for short runs. Longer runs need the
 * same frequency per ten minutes before suggesting a settings change. */
function hitchScore(r: SessionRecap): number {
  return r.hitches / Math.max(1, r.seconds / 600)
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']

/** "2026-01-02T10:00:00" (as the log writes it, UTC) -> "2 Jan 10:00"; anything else passes through */
export function formatWhen(started: string): string {
  if (!started) return started
  const hasZone = /(?:Z|[+-]\d{2}:?\d{2})$/i.test(started)
  const d = new Date(hasZone ? started : started + 'Z')
  if (Number.isNaN(d.getTime())) return started
  const mon = MONTHS[d.getMonth()]
  if (!mon) return started
  const hh = String(d.getHours()).padStart(2, '0')
  const mm = String(d.getMinutes()).padStart(2, '0')
  return `${d.getDate()} ${mon} ${hh}:${mm}`
}

/** seconds -> "45 s", "12 min", "1 h 5 min", "2 h" */
export function formatDuration(secs: number): string {
  if (!Number.isFinite(secs) || secs <= 0) return 'under a minute'
  if (secs < 60) return `${Math.round(secs)} s`
  const min = Math.round(secs / 60)
  if (min < 60) return `${min} min`
  const h = Math.floor(min / 60)
  const m = min % 60
  return m ? `${h} h ${m} min` : `${h} h`
}

/** friendly one-number chips for the card, only for what the log actually said */
export function recapChips(r: SessionRecap): string[] {
  if (!r.exists) return []
  const chips: string[] = []
  if (r.seconds > 0) chips.push(formatDuration(r.seconds))
  if (r.resolution) chips.push(r.resolution)
  if (r.upscaler) chips.push(r.upscalerScale ? `${r.upscaler} @ ${r.upscalerScale}` : r.upscaler)
  if (r.hdr) chips.push(r.hdr === 'off' ? 'HDR off' : `HDR ${r.hdr}`)
  if (r.rayTracing) chips.push(`RT ${r.rayTracing}`)
  if (r.fpsMedian != null) chips.push(r.fpsLow != null ? `${Math.round(r.fpsMedian)} fps median · ${Math.round(r.fpsLow)} low (base)` : `${Math.round(r.fpsMedian)} fps median (base)`)
  if (r.fpsMedian == null && r.fgPresentedEachLast != null) chips.push(`FG ${r.fgPresentedEachLast} a present`)
  else if (r.fgPresentedEachLast != null) chips.push(`FG ${r.fgPresentedEachLast}/present`)
  if (r.frameWarpWarped > 0) chips.push(`Warp ${r.frameWarpWarped.toLocaleString('en')}`)
  if (r.rrFallbacks > 0) chips.push(`RR fallback ×${r.rrFallbacks}`)
  if (r.hitches > 0) chips.push(`${r.hitches} hitch${r.hitches === 1 ? '' : 'es'}`)
  return chips
}

/** the one-line stats for a quiet card: only what the log actually said, no invented parts */
export function recapStatsLine(r: SessionRecap): string {
  if (!r.exists) return ''
  const parts: string[] = []
  if (r.seconds > 0) parts.push(formatDuration(r.seconds))
  if (r.resolution) parts.push(r.resolution)
  if (r.fpsMedian != null) parts.push(`${Math.round(r.fpsMedian)} fps median`)
  if (r.upscaler) parts.push(r.upscalerScale ? `${r.upscaler} @ ${r.upscalerScale}` : r.upscaler)
  return parts.join(' · ')
}

/** plain-language hints for the known troubles a recap can show; actionable, no log jargon first */
export function recapHints(r: SessionRecap): RecapHint[] {
  if (!r.exists) return [{ tone: 'info', text: 'No readable session log yet. Play once and this card fills in from that session.' }]
  const hints: RecapHint[] = []
  if (r.outcome === 'error') {
    hints.push({ tone: 'bad', text: 'That session ended with an error' + (r.firstError ? `: ${r.firstError}` : '') + '. The console and the full log keep the detail.' })
  } else if (r.outcome === 'interrupted') {
    hints.push({ tone: 'warn', text: 'That session stopped without the game closing itself (a crash, a kill, or the PC slept). If it happens again, try the safe start.' })
  }
  if (r.fgResult39Episodes >= RESULT39_EPISODE_HINT || r.fgResult39Lines >= 3) {
    hints.push({
      tone: 'warn',
      text: `Frame generation kept refusing to start (result 39: the card's memory is over Streamline's budget) in ${r.fgResult39Episodes} episode${r.fgResult39Episodes === 1 ? '' : 's'}. Free up VRAM or lower the output resolution, then play again.`,
    })
  }
  if (r.rrFallbacks > 0) {
    hints.push({
      tone: 'warn',
      text: `Ray Reconstruction fell back to plain Super Resolution ${r.rrFallbacks} time${r.rrFallbacks === 1 ? '' : 's'} (the G-buffer was smaller than the scene). That is expected at some sizes; if ray-traced reflections look noisy, raise the render scale so they match.`,
    })
  }
  if (r.frameWarpWarped > 0 && r.distortionField === 'unavailable') {
    hints.push({
      tone: 'warn',
      text: `Frame Warp warped ${r.frameWarpWarped.toLocaleString('en')} frames, but the distortion field for generated frames was unavailable, so generated frames stayed unwarped. Plain warped frames still worked.`,
    })
  } else if (r.frameWarpWarped > 0 && r.distortionField === 'not_seen') {
    hints.push({
      tone: 'info',
      text: `Frame Warp warped ${r.frameWarpWarped.toLocaleString('en')} frames. No distortion-field line appeared in the log, which is expected while that experimental option is off.`,
    })
  }
  if (hitchScore(r) >= HITCH_HINT) {
    const frequent = hitchScore(r) >= HITCH_BAD_HINT
    const rate = r.seconds >= 60 ? ' (' + (r.hitches * 60 / r.seconds).toFixed(1) + ' per minute)' : ''
    const worst = r.longestHitchMs != null ? ' The longest was ' + Math.round(r.longestHitchMs) + ' ms.' : ''
    hints.push({ tone: frequent ? 'bad' : 'warn', text: r.hitches + ' long frames logged' + rate + '.' + worst
      + (frequent ? ' If you noticed stutter, try a lower cap on the same route.' : ' Compare another run on the same route.') })
  }
  if (r.outcome === 'clean' && hints.length === 0) {
    hints.push({ tone: 'ok', text: 'Clean session, nothing in the log asks for attention.' })
  }
  return hints
}

/**
 * Quick fixes for the card's hints, aligned with recapHints' thresholds. Pure mapping only:
 * 'fg-ngx' is main.ts's existing next-start NGX handler, 'open-switches' pre-filters the
 * switches page, 'open-tab' opens a page (Play carries the frame cap row). No writes happen here.
 */
export function recapFixes(r: SessionRecap): RecapFix[] {
  if (!r.exists) return []
  const fixes: RecapFix[] = []
  const add = (f: RecapFix) => {
    if (!fixes.some(x => x.kind === f.kind && x.search === f.search && x.tab === f.tab)) fixes.push(f)
  }
  if (r.fgResult39Episodes >= RESULT39_EPISODE_HINT || r.fgResult39Lines >= 3) {
    add({ id: 'result39-ngx', label: 'Switch to NGX frame generation for next start', kind: 'fg-ngx' })
  }
  if (r.rrFallbacks > 0) {
    add({ id: 'rr-upscaler', label: 'Open upscaler switches', kind: 'open-switches', search: 'LARP_UPSCALER' })
    add({ id: 'rr-rt-preset', label: 'Open ray-tracing preset', kind: 'open-switches', search: 'LARP_RT_PRESET' })
  }
  const warpOffDefaults =
    (r.warpOrbit != null && r.warpOrbit !== 0) || (r.warpStickPitch != null && r.warpStickPitch !== 0) || (r.warpEdgePad != null && r.warpEdgePad !== 96)
  if (r.frameWarpWarped > 0 && r.distortionField === 'unavailable') {
    add({
      id: 'warp-field',
      label: 'Open Frame Warp switches',
      kind: 'open-switches',
      search: 'LARP_FRAME_WARP',
      note: 'Rollback: turn LARP_FRAME_WARP_FG_FIELD off (0) to go back to no distortion field.',
    })
  } else if (r.frameWarpWarped > 0 && (r.distortionField === 'not_seen' || warpOffDefaults)) {
    add({
      id: 'warp-switches',
      label: 'Open Frame Warp switches',
      kind: 'open-switches',
      search: 'LARP_FRAME_WARP',
      note: 'Rollback: turn LARP_FRAME_WARP_FG_FIELD off (0) to go back to no distortion field.',
    })
  }
  if (hitchScore(r) >= HITCH_HINT) {
    add({ id: 'hitches-frame-cap', label: 'Show frame cap', kind: 'open-tab', tab: 'play' })
  }
  return fixes
}

export interface RecapPrimaryIssue {
  tone: 'bad' | 'warn'
  text: string
  /** the one-click fixes mapped to this issue (none for an outcome hint: no fix is mapped to it) */
  fixes: RecapFix[]
}

/**
 * The single highest-priority issue for the card's quiet default: the first bad/warn hint in
 * recapHints' order (outcome, then result-39, RR fallback, warp field, hitches), with only the
 * fixes mapped to that issue. Info and ok hints are not issues here; they stay in Details.
 */
export function recapPrimaryIssue(r: SessionRecap): RecapPrimaryIssue | null {
  if (!r.exists) return null
  const hint = recapHints(r).find(h => h.tone === 'bad' || h.tone === 'warn')
  if (!hint) return null
  const all = recapFixes(r)
  let fixes: RecapFix[] = []
  if (r.outcome === 'error' || r.outcome === 'interrupted') {
    fixes = []
  } else if (r.fgResult39Episodes >= RESULT39_EPISODE_HINT || r.fgResult39Lines >= 3) {
    fixes = all.filter(f => f.id === 'result39-ngx')
  } else if (r.rrFallbacks > 0) {
    fixes = all.filter(f => f.id === 'rr-upscaler' || f.id === 'rr-rt-preset')
  } else if (r.frameWarpWarped > 0 && r.distortionField === 'unavailable') {
    fixes = all.filter(f => f.id === 'warp-field')
  } else if (hitchScore(r) >= HITCH_HINT) {
    fixes = all.filter(f => f.id === 'hitches-frame-cap')
  }
  return { tone: hint.tone as 'bad' | 'warn', text: hint.text, fixes }
}

/** the copy/export summary: plain lines through the same redaction as Copy history
 * (user paths, listed secrets, invite- and friend-code-shaped tokens), no log dump.
 * The first-error line is free-form log text, so scrubUser alone was not enough. */
export function recapSummaryText(r: SessionRecap, secrets: string[] = []): string {
  if (!r.exists) return 'Last session: no readable session log yet.'
  const out: string[] = ['Last session recap']
  out.push(`When: ${formatWhen(r.started) || 'unknown'} · ${formatDuration(r.seconds)} · ${r.outcome === 'clean' ? 'closed cleanly' : r.outcome}`)
  const parts: string[] = []
  if (r.resolution) parts.push(`resolution ${r.resolution}`)
  if (r.upscaler) parts.push(`upscaler ${r.upscaler}${r.upscalerScale ? ` @ ${r.upscalerScale}` : ''}`)
  if (r.hdr) parts.push(`HDR ${r.hdr}`)
  if (r.rayTracing) parts.push(`ray tracing ${r.rayTracing}`)
  if (parts.length) out.push(parts.join(' · '))
  if (r.fpsMedian != null) out.push(`Base fps: median ${Math.round(r.fpsMedian)}${r.fpsLow != null ? `, low ${Math.round(r.fpsLow)}` : ''} (before frame generation)`)
  if (r.fgPresentedEachLast != null) out.push(`Frame generation: ${r.fgPresentedEachLast} presented each (last; max ${r.fgPresentedEachMax ?? r.fgPresentedEachLast})`)
  if (r.fgResult39Lines > 0) out.push(`Result-39 stalls: ${r.fgResult39Episodes} episode(s), ${r.fgResult39Lines} log line(s), ${r.fgPausedLines} pause line(s)`)
  if (r.frameWarpWarped > 0) {
    out.push(`Frame Warp: ${r.frameWarpWarped.toLocaleString('en')} warped`)
    const tune: string[] = []
    if (r.warpOrbit != null) tune.push(`orbit ${r.warpOrbit}`)
    if (r.warpStickPitch != null) tune.push(`stick pitch ${r.warpStickPitch}`)
    if (r.warpEdgePad != null) tune.push(`edge pad ${r.warpEdgePad}`)
    if (tune.length) out.push(`Camera tuning: ${tune.join(' · ')}`)
    out.push(`Distortion field: ${r.distortionField === 'not_seen' ? 'not in the log' : r.distortionField}`)
  }
  if (r.rrFallbacks > 0) out.push(`Ray Reconstruction fell back to Super Resolution: ${r.rrFallbacks} time(s)`)
  if (r.hitches > 0) out.push(`Hitches: ${r.hitches}`)
  if (r.firstError) out.push(`First error: ${r.firstError}`)
  const hints = recapHints(r).filter(h => h.tone !== 'ok')
  if (hints.length) {
    out.push('')
    out.push('Worth knowing:')
    for (const h of hints) out.push(`- ${h.text}`)
  }
  return redact(out.join('\n'), secrets) + '\n'
}