// Small pure helpers for the status chip, safe start, the support report, causeway:// links,
// switching to a friend's build and prepare shaders. No dom and no tauri here, so `node --test`
// can check them (tests/wins.test.ts).

import { cleanCode, showCode } from './friends-data.ts'
import { coopJoinCheck } from './features.ts'

/* ---- the status chip on the home ---- */

export type ChipTone = 'ok' | 'warn' | 'bad' | 'wait'

export interface ChipInput {
  /** null: the pc checks have not answered yet */
  checks: { tone: 'ok' | 'warn' | 'bad' | 'info'; title: string }[] | null
  /** the game file check's message when the files differ, else null */
  gameMismatch: string | null
  /** a new causeway is out */
  update: boolean
}

export interface Chip {
  tone: ChipTone
  text: string
  /** the tooltip: one line per thing to check */
  detail: string
}

/** pc checks, game files and the update in one chip: green "pc ready", amber "n things to check", red */
export function statusChip(i: ChipInput): Chip {
  if (!i.checks) return { tone: 'wait', text: 'Checking this PC', detail: 'The PC checks run in the background' }
  const bad: string[] = i.checks.filter(c => c.tone === 'bad').map(c => c.title)
  const warn: string[] = i.checks.filter(c => c.tone === 'warn').map(c => c.title)
  if (i.gameMismatch) bad.push(`Game files: ${i.gameMismatch}`)
  if (i.update) warn.push('A new Causeway is out')
  const all = [...bad, ...warn]
  if (!all.length) return { tone: 'ok', text: 'PC ready', detail: 'PC checks fine, game files match, Causeway up to date' }
  const n = all.length
  const text = bad.length ? (n === 1 ? '1 thing to fix' : `${n} things to fix`) : n === 1 ? '1 thing to check' : `${n} things to check`
  return { tone: bad.length ? 'bad' : 'warn', text, detail: all.join('\n') }
}

/* ---- safe start after crashes ---- */

export interface RunLike {
  latest?: boolean
  summary: { started: string; cleanEnd: boolean; cause: string; lines: number }
}

/** the run ended without the game's own "title: ending" line AND recorded a real crash/failure
 * cause (panic, GPU device removed, access violation, OOM, commit limit, unhandled exception).
 * Alt+F4, Task Manager and Stop-Process are not treated as crashes. */
export function crashed(r: RunLike): boolean {
  return r.summary.lines > 0 && !!r.summary.started && !r.summary.cleanEnd && r.summary.cause.trim().length > 0
}

/** the last two runs (newest first, as the backend gives them) both crashed */
export function twoCrashes(runs: RunLike[]): boolean {
  return runs.length >= 2 && crashed(runs[0]) && crashed(runs[1])
}

/* ---- the support report ---- */

/** C:\Users\<name>\... becomes C:\Users\<you>\... (either slash, any drive, any case).
 * A given exact profile path (either slash) becomes %USERPROFILE% first, which also covers
 * profiles outside C:\Users. */
export function scrubUser(text: string, profile = ''): string {
  let out = text
  if (profile) {
    out = out.split(profile).join('%USERPROFILE%')
    const swapped = profile.replace(/\\/g, '/')
    if (swapped !== profile) out = out.split(swapped).join('%USERPROFILE%')
  }
  return out.replace(/([A-Za-z]:[\\/]+Users[\\/]+)(?!<you>)[^\\/\s"'<>|:*?]+/gi, '$1<you>')
}

/** the report leaves out names and codes: each secret (nickname, friend codes, invite codes) and
 * anything shaped like a friend code (XXXX-XXXX), a co-op invite (sixm-...) or a LARP_COOP /
 * LARP_COOP_NAME assignment value becomes <hidden> */
export function redact(text: string, secrets: string[], profile = ''): string {
  let out = scrubUser(text, profile)
  for (const s of [...new Set(secrets.map(x => x.trim()).filter(x => x.length >= 3))].sort((a, b) => b.length - a.length)) {
    // case-insensitive exact match, like rig.rs scrub_for_export: a nickname or code
    // written in another case in a raw log line must not survive either copy path
    out = out.replace(new RegExp(s.replace(/[.*+?^\${}()|[\]\\]/g, '\\$&'), 'gi'), '<hidden>')
  }
  return out
    .replace(/\bsixm-[A-Za-z0-9-]+/gi, '<hidden>')
    .replace(/\b[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}\b/gi, '<hidden>')
    .replace(/(LARP_COOP\s*=\s*)["']?(?!host\b)[^"'\s]+["']?/gi, '$1<hidden>')
    .replace(/(LARP_COOP_NAME\s*=\s*)(?:"[^"]*"|'[^']*'|[^\s"',;\]\)}]+)/gi, '$1<hidden>')
}

/** local wall-clock stamp for reports: YYYY-MM-DD HH:mm */
export function localStamp(d = new Date()): string {
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`
}

export interface ReportInput {
  version: string
  build: string
  gpu: string
  ramMb: number | null
  lastRun: { label: string; cleanEnd: boolean; cause: string; firstError: string } | null
  checks: { title: string; tone: string; detail: string }[] | null
  log: string[]
  now: string
  /** nickname, friend codes, invite codes: left out of the report */
  secrets?: string[]
  /** the exact profile path, when known: becomes %USERPROFILE% */
  profile?: string
}

export function supportReport(i: ReportInput): string {
  const out: string[] = ['Causeway support report', `Made: ${i.now}`, '']
  out.push(`Launcher: Causeway ${i.version}`)
  out.push(`Installed build: ${i.build || 'Unknown'}`)
  out.push(`GPU and driver: ${i.gpu || 'Not in the logs yet'}`)
  out.push(`RAM: ${i.ramMb ? `${Math.round(i.ramMb / 1024)} GB` : 'Unknown'}`)
  out.push('')
  if (i.lastRun) {
    const how = i.lastRun.cleanEnd ? 'Closed cleanly' : i.lastRun.cause ? `Ended: ${i.lastRun.cause}` : 'Ended without the game closing it (crash or killed)'
    out.push(`Last run (${i.lastRun.label}): ${how}`)
    if (i.lastRun.firstError) out.push(`First error: ${i.lastRun.firstError}`)
    out.push('Exit code: last line of play.log (larp.exe exit code ...) and logs\\last-exit.txt')
  } else {
    out.push('Last run: none in the logs')
  }
  out.push('')
  out.push('PC checks:')
  if (!i.checks) out.push('  Not checked yet')
  else for (const c of i.checks) out.push(`  ${c.tone.padEnd(4)} ${c.title}: ${c.detail}`)
  out.push('')
  out.push(`Last ${i.log.length} lines of play.log:`)
  for (const l of i.log) out.push(`  ${l}`)
  return redact(out.join('\n'), i.secrets ?? [], i.profile ?? '') + '\n'
}
/* ---- settings.ini audit lines (the snapshot's iniShadows half, beside the report) ---- */

export interface IniAuditLike {
  unknownKeys?: string[]
  riskyUntested?: string[]
  untestedCount?: number
}

/** first 8 key names, then (+n more); the caller puts the full list in a title attribute */
function previewKeys(keys: string[]): string {
  const shown = keys.slice(0, 8)
  return shown.join(', ') + (keys.length > shown.length ? ` (+${keys.length - shown.length} more)` : '')
}

/** the audit's lines for the Play banner, or [] when it needs no attention. lowVram is the
 * VRAM half only (vramGb <= 8): unknown/0 fail open, so a risky line waits for a real reading. */
export function iniAuditLines(audit: IniAuditLike | undefined | null, lowVram: boolean, gb = 8): string[] {
  if (!audit) return []
  const unknown = audit.unknownKeys ?? []
  const risky = audit.riskyUntested ?? []
  const count = audit.untestedCount ?? 0
  const lines: string[] = []
  if (unknown.length) {
    lines.push(`settings.ini also has keys this launcher does not know (${unknown.length}): ${previewKeys(unknown)} — they may come from another build's settings. Nothing was changed.`)
  }
  if (lowVram && risky.length) {
    lines.push(`${risky.length} risky texture/video-memory settings for this ${gb} GB card: ${previewKeys(risky)} — may cause stutter or flicker. Nothing was changed.`)
  }
  if (count >= 10 && !lines.length) {
    lines.push(`settings.ini has ${count} non-default [untested] settings — that looks like a copied profile from another build. Nothing was changed.`)
  }
  return lines
}

/** the same lines as one string ("" when clean), for the report sheet and tests */
export function iniAuditSummary(audit: IniAuditLike | undefined | null, lowVram: boolean, gb = 8): string {
  return iniAuditLines(audit, lowVram, gb).join('\n')
}

/* ---- pc.txt for the export zip (built only from data the launcher already has) ---- */

export interface ExportPcInput {
  now: string
  version: string
  build: string
  gpu: string
  detected: {
    gpu: { name: string; vendor: string; vramMb: number; series: string }
    cores: number
    threads: number
    ramMb: number
    width: number
    height: number
    refresh: number
  } | null
  checks: { title: string; tone: string; detail: string }[] | null
  lastRun: {
    label: string
    cleanEnd: boolean
    cause: string
    firstError: string
    warns: number
    errors: number
    freezes: number
    fps: number | null
  } | null
  iniAudit?: { unknown: number; risky: number; untested: number }
  secrets?: string[]
  profile?: string
}

/** pc.txt for the export zip: existing data only (no new probes). The Rust side appends the
 * layer exe's size/mtime/SHA-256 line and scrubs again; secrets leave here too. */
export function exportPcText(i: ExportPcInput): string {
  const out: string[] = ['Causeway PC', `Made: ${i.now}`, '']
  out.push(`Launcher: Causeway ${i.version}`)
  out.push(`Installed build: ${i.build || 'Unknown'}`)
  out.push(`GPU and driver: ${i.gpu || 'Not in the logs yet'}`)
  if (i.detected) {
    const d = i.detected
    out.push(`Detected GPU: ${d.gpu.name || 'Unknown'} (${d.gpu.vendor || 'unknown'}${d.gpu.series ? `, ${d.gpu.series}` : ''}, ${d.gpu.vramMb} MB VRAM)`)
    out.push(`CPU: ${d.cores} cores, ${d.threads} threads`)
    out.push(`RAM: ${d.ramMb} MB`)
    out.push(`Screen: ${d.width || '?'}x${d.height || '?'}${d.refresh ? ` @ ${d.refresh} Hz` : ''}`)
  } else {
    out.push('Detected PC: not read')
  }
  out.push('')
  out.push('PC checks:')
  if (!i.checks) out.push('  Not checked yet')
  else for (const c of i.checks) out.push(`  ${c.tone} ${c.title}: ${c.detail}`)
  out.push('')
  if (i.lastRun) {
    const r = i.lastRun
    const how = r.cleanEnd ? 'Closed cleanly' : r.cause ? `Ended: ${r.cause}` : 'Ended without the game closing it (crash or killed)'
    out.push(`Last run (${r.label}): ${how}`)
    if (r.firstError) out.push(`First error: ${r.firstError}`)
    out.push(`Warnings: ${r.warns}, errors: ${r.errors}, freezes: ${r.freezes}, fps: ${r.fps === null ? 'unknown' : Math.round(r.fps)}`)
  } else {
    out.push('Last run: none in the logs')
  }
  if (i.iniAudit) {
    out.push('')
    out.push(`settings.ini audit: ${i.iniAudit.unknown} unknown keys, ${i.iniAudit.risky} risky overrides, ${i.iniAudit.untested} non-default [untested] settings (counts only)`)
  }
  return redact(out.join('\n'), i.secrets ?? [], i.profile ?? '') + '\n'
}

/* ---- causeway:// links ---- */

export type Link = { kind: 'add'; code: string } | { kind: 'join'; invite: string }

/** causeway://add/ABCD-EFGH and causeway://join/<invite>, checked as the fields check them */
export function parseLink(url: string): Link | null {
  const m = /^causeway:\/\/(add|join)\/+([^?#]*)/i.exec(url.trim())
  if (!m) return null
  let rest: string
  try {
    rest = decodeURIComponent(m[2]).replace(/\/+$/, '')
  } catch {
    return null
  }
  if (m[1].toLowerCase() === 'add') {
    const code = cleanCode(rest)
    return code ? { kind: 'add', code } : null
  }
  const invite = coopJoinCheck(rest)
  return invite.ok ? { kind: 'join', invite: rest.trim() } : null
}

export function inviteLink(code: string): string {
  return `causeway://add/${showCode(code)}`
}

/* ---- wrong build? switch ---- */

export interface RollbackLike {
  name: string
  path: string
}

/** the rollback that installs `build` ("ab-1229"), if the play folder has one */
export function rollbackFor(build: string | undefined, rollbacks: RollbackLike[]): RollbackLike | null {
  const want = (build ?? '').trim().toLowerCase()
  if (!want || want === 'unknown') return null
  return rollbacks.find(r => r.name.trim().toLowerCase() === want) ?? null
}

/* ---- prepare shaders: the protocol of the rig's notes on DILIH 1.4.1's launcher ---- */

export type PrepPhase = 'list' | 'shaders' | 'pipelines'

export interface PrepProgress {
  phase: PrepPhase | string
  done: number
  total: number
  /** larp's estimate for the whole precompile, null while it says `?` */
  secs: number | null
}

/** `progress <done>/<total> <phase> <seconds left>`: exactly four words, else not progress. An
 * older larp without --progress draws `pipelines [###...] 50/200  12/s  ETA 0:01:05` on stderr. */
export function prepProgress(line: string): PrepProgress | null {
  const m = /^progress (\d+)\/(\d+) (\S+) (\d+|\?)$/.exec(line)
  if (m) return { phase: m[3], done: Number(m[1]), total: Number(m[2]), secs: m[4] === '?' ? null : Number(m[4]) }
  const b = /^(\S+)\s+\[[#.]*\]\s+(\d+)\/(\d+)\s.*?ETA (\d+):(\d\d):(\d\d)/.exec(line.trim())
  if (b) return { phase: b[1], done: Number(b[2]), total: Number(b[3]), secs: Number(b[4]) * 3600 + Number(b[5]) * 60 + Number(b[6]) }
  return null
}

export const PHASE_TEXT: Record<string, string> = {
  list: 'Checking what changed',
  shaders: "Translating the game's shaders",
  pipelines: 'Making pipelines',
}

/** the step a time is rounded to: 1 min under 15 min, 5 under an hour, 10 above */
function step(min: number): number {
  return min < 15 ? 1 : min < 60 ? 5 : 10
}

/** whole minutes, rounded up to the step (never 0 while work remains) */
export function roundMinutes(secs: number): number {
  const min = Math.max(1, Math.ceil(secs / 60))
  const st = step(min)
  return Math.ceil(min / st) * st
}

export function minutesText(min: number): string {
  if (min < 60) return `About ${min} min left`
  const h = Math.floor(min / 60)
  const m = min % 60
  return m ? `About ${h} h ${m} min left` : `About ${h} h left`
}

/** larp's estimate followed by a moving average (about 15 s), counted down between lines and
 * rounded so it does not jump: a shown time goes up only when it is two steps more. */
export class EtaSmoother {
  private samples: { secs: number; at: number }[] = []
  private shown: number | null = null

  push(secs: number | null, now: number): void {
    if (secs === null || !Number.isFinite(secs)) return
    this.samples.push({ secs, at: now })
    this.samples = this.samples.filter(x => now - x.at <= 15_000)
  }

  /** seconds left now, or null before the first estimate */
  seconds(now: number): number | null {
    if (!this.samples.length) return null
    const left = this.samples.map(x => x.secs - (now - x.at) / 1000)
    return Math.max(0, left.reduce((a, b) => a + b, 0) / left.length)
  }

  text(now: number, workLeft = true): string {
    const secs = this.seconds(now)
    if (secs === null) return 'Working out the time left'
    if (secs < 60) {
      this.shown = null
      return workLeft || secs > 0 ? 'Under a minute left' : 'Almost done'
    }
    const min = roundMinutes(secs)
    if (this.shown === null || min < this.shown || min >= this.shown + 2 * step(this.shown)) this.shown = min
    return minutesText(this.shown)
  }
}

/** "12,345 of 90,000" */
export function countText(p: PrepProgress): string {
  return p.total ? `${p.done.toLocaleString('en')} of ${p.total.toLocaleString('en')}` : ''
}

/** the last summary line, in a few plain words */
export function prepSummary(line: string): string {
  const t = line.trim()
  if (/^precompile: up to date/i.test(t)) return 'Shaders are up to date.'
  const only = /^precompile: translate only: (\d+) of (\d+) shader containers ready in (\d+) s; no pipelines made/i.exec(t)
  if (only) return `Shaders translated only: ${Number(only[1]).toLocaleString('en')} of ${Number(only[2]).toLocaleString('en')} ready, ${only[3]} s. No pipelines made.`
  const m = /^precompile: (\d+) pipelines in (\d+) s .*?: (\d+) compiled, (\d+) already cached/i.exec(t)
  if (m) return `Shaders ready: ${Number(m[3]).toLocaleString('en')} made, ${Number(m[4]).toLocaleString('en')} already there, ${m[2]} s.`
  return t.replace(/^precompile:\s*/i, '')
}

/** prepare shaders before play: auto (only what is stale), fast (translate only), balanced (used and compute
 * pipelines), full (all pipelines) or off */
export type PrepMode = 'auto' | 'fast' | 'balanced' | 'full' | 'off'
export const PREP_MODE_KEY = 'causeway.prepMode'
/** the build the last whole, uncancelled prepare finished for */
export const PREP_READY_KEY = 'causeway.shadersReady'

/** Key only the current window's message. The layer still checks the
 * actual shader inputs and cache stamp at each automatic prepare. */
export function prepContext(s: {
  build: string; reviewKey: string; frameRate: string; seriesS: boolean
  paths: { root: string; src: string; exe: string }
  iniShadows?: { stamp: string } | null
}, mode: PrepMode, driver: string): string {
  return JSON.stringify([
    s.paths.root, s.paths.src, s.paths.exe, s.build, s.reviewKey, s.frameRate,
    s.seriesS, s.iniShadows?.stamp, mode, driver,
  ])
}

export function prepStatus(note: string, origin: string, current: string, ready: string | null): string {
  if (note && origin && current === origin) return note
  return ready ? `Last completed preparation for build ${ready}.` : 'No completed preparation recorded.'
}


export function readPrepMode(raw: string | null): PrepMode {
  if (raw === 'on') return 'full'
  return raw === 'auto' || raw === 'fast' || raw === 'balanced' || raw === 'full' || raw === 'off' ? raw : 'auto'
}

export interface PrepFlags {
  ifNeeded: boolean
  usedOnly: boolean
  translateOnly: boolean
}

/** the flags of the prepare before play: auto uses --used-only on the first prepare after a new build;
 * fast translates only; balanced makes the used and compute pipelines; full makes all pipelines */
export function prepFlags(mode: PrepMode, build: string, readyFor: string | null): PrepFlags | null {
  if (mode === 'off') return null
  if (mode === 'fast') return { ifNeeded: true, usedOnly: false, translateOnly: true }
  if (mode === 'balanced') return { ifNeeded: true, usedOnly: true, translateOnly: false }
  if (mode === 'full') return { ifNeeded: true, usedOnly: false, translateOnly: false }
  return { ifNeeded: true, usedOnly: readyFor !== build, translateOnly: false }
}

/* ---- pc setup: what is recommended, what is optional, what waits for a restart ---- */

export interface PcCheckLike {
  id: string
  tone: 'ok' | 'warn' | 'bad' | 'info'
  fix: string | null
  reboot: boolean
}

export interface PcFixResult {
  ok: boolean
  text: string
}

/** a fix that worked but needs a restart of Windows: its check disagrees until then, so no button */
export function pcAwaitsRestart(c: PcCheckLike, fixed: PcFixResult | undefined): boolean {
  return !!fixed?.ok && c.reboot && c.tone !== 'ok'
}

/** the line under a row after a fix: fixed (the check agrees), restart (waits for windows),
 * failed, or nothing (no fix ran, or the check disagrees with a fix that said it worked) */
export function pcFixState(c: PcCheckLike, fixed: PcFixResult | undefined): 'fixed' | 'restart' | 'failed' | null {
  if (!fixed) return null
  if (!fixed.ok) return 'failed'
  if (c.tone === 'ok') return 'fixed'
  if (c.reboot) return 'restart'
  // an informational row with a fix (the Defender exclusions) cannot be read back without
  // admin rights, so a successful fix is treated as fixed instead of leaving the button stuck
  return c.tone === 'info' && c.fix ? 'fixed' : null
}

export interface PcCounts<C extends PcCheckLike> {
  /** worth fixing or fix this, not waiting for a restart (the header and the rail badge) */
  todo: C[]
  /** what the primary fix button runs: the recommended rows that have a one-click fix */
  recommended: C[]
  /** optional rows with a one-click fix: their own buttons only */
  optional: C[]
  /** fixed, waiting for a restart of windows */
  restart: C[]
}

/** blocked: a fix that cannot run now (the nvidia profile while the game runs) */
export function pcCounts<C extends PcCheckLike>(checks: readonly C[], fixed: ReadonlyMap<string, PcFixResult>, blocked: (c: C) => boolean = () => false): PcCounts<C> {
  const restart = checks.filter(c => pcAwaitsRestart(c, fixed.get(c.id)))
  const live = checks.filter(c => !restart.includes(c))
  const todo = live.filter(c => c.tone === 'warn' || c.tone === 'bad')
  return {
    todo,
    recommended: todo.filter(c => c.fix && !blocked(c)),
    optional: live.filter(c => c.tone === 'info' && c.fix && !blocked(c) && pcFixState(c, fixed.get(c.id)) !== 'fixed'),
    restart,
  }
}

/* ---- frame generation / Reflex 2 status on the Play page ---- */

export type FgLogIssue = 'oneframe' | 'budget' | 'off' | null

/** One message for the Play banner and the Windows notification. */
export function frameWarning(issue: NonNullable<FgLogIssue>): string {
  switch (issue) {
    case 'budget': return 'Streamline refused frame generation (result 39). Lower texture detail to free video memory, or try NGX on the next start.'
    case 'off': return 'Streamline switched off after repeated 1× output. Check whether generation resumes in gameplay before switching to NGX.'
    case 'oneframe': return 'Streamline reported 1× with HDR10. Keep the game in focus and check again during play. If it persists, try NGX on the next start.'
  }
}

/** a live log line that says DLSS frame generation is not producing frames */
export function fgLogIssue(line: string): FgLogIssue {
  if (!line.includes('frame generation')) return null
  if (/an HDR10 picture/i.test(line) && /one frame a present/i.test(line)) return 'oneframe'
  if (/still off after/i.test(line) && /result 39\b/i.test(line)) return 'budget'
  if (/showed one frame a present that long/i.test(line) && /switched off/i.test(line)) return 'off'
  return null
}

/** which live issue wins when several have been seen: the budget refusal is the real cause,
 * then a switch-off, then one frame a present. A later lower-priority line never hides a
 * higher one, and 'oneframe' never overrides 'budget'. */
export function fgIssuePriority(issue: FgLogIssue): number {
  return issue === 'budget' ? 3 : issue === 'off' ? 2 : issue === 'oneframe' ? 1 : 0
}

/** a running line generating frames again (presented_each>=2): an earlier failure episode is over */
export function fgIssueClearedBy(line: string): boolean {
  if (!line.includes('frame generation')) return false
  const m = /presented_each\s*=\s*(\d+)/.exec(line)
  return !!m && Number(m[1]) >= 2
}

/** the sticky issue after one more log line: cleared by a generating running line, raised
 * only by a strictly higher-priority failure, otherwise kept as it was */
export function fgNextIssue(current: FgLogIssue, line: string): FgLogIssue {
  if (fgIssueClearedBy(line)) return null
  const issue = fgLogIssue(line)
  if (!issue) return current
  return fgIssuePriority(issue) > fgIssuePriority(current) ? issue : current
}
