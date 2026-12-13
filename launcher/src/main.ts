// Causeway: a launcher for the daily script play\bin\launch.ps1 (or launch-200-fix.ps1).
// A modified version of the VODKA launcher by skuza and contributors
// (https://github.com/skuza-oss/vodka), GPL-3.0-or-later. Modified 2026-12-09: the shell, chrome,
// themes, palette drawer, settings rows and console come from vodka; the pages and the backend
// were rewritten to drive the daily launch script. See CREDITS.md.
// Second pass (same day): easy and advanced modes, speed presets, profiles, the launch diff, run
// history and the last-session summary. Ideas borrowed from other launchers are listed in CREDITS.md.
// Fourth pass (2026-12-10): one chrome for easy and advanced after vodka's layout (rail, "ready to
// play" home of quick setting rows, status line, footer bar with the play button), and pc setup as
// its own page with a count badge and "apply all".

import { invoke } from '@tauri-apps/api/core'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  boolOn,
  boolOp,
  choiceIndex,
  choiceOp,
  choicesOf,
  easyShaderOptions,
  featureOf,
  GROUPS,
  lineText,
  numberOp,
  numberShown,
  quote,
  SHADER_SWITCH,
  shaderOptions,
  showVal,
  stateText,
  textOp,
  unq,
} from './features'
import type { Choice, Feature, Op, ShaderOpt } from './features'
import { icons } from './icons'
import {
  applyThemeToDocument,
  buildThemeForPreset,
  contrastInkForHex,
  CORE_TOKEN_KEYS,
  detectActivePreset,
  formatCssTokensSnippet,
  getPreset,
  hasCustomTokenOverrides,
  isValidHex,
  normalizeHex,
  PALETTE_PRESETS,
  resolveEffectiveTokens,
  THEME_TOKENS,
} from './palette'
import type {
  DiffLine,
  LogChunk,
  LogFilter,
  LogLine,
  Mode,
  PresetId,
  Run,
  Snapshot,
  Startup,
  Status,
  SwitchView,
  Tab,
  Theme,
} from './types'
import './theme.css'
import './style.css'
import './shell.css'
import './causeway.css'

const TABS: { id: Tab; label: string; icon: string }[] = [
  { id: 'play', label: 'play', icon: icons.play },
  { id: 'switches', label: 'switches', icon: icons.toggles },
  { id: 'profiles', label: 'profiles', icon: icons.stack },
  { id: 'setup', label: 'pc setup', icon: icons.wrench },
  { id: 'settings', label: 'settings', icon: icons.settings },
  { id: 'console', label: 'console', icon: icons.console },
]

/** the pages easy mode keeps in the rail; any other page is a visit to advanced */
const EASY_TABS: Tab[] = ['play', 'setup', 'settings']

/* the quick controls on the play page and the switches behind them */
const EXTRAS = [
  'LARP_BUFFER_AHEAD',
  'LARP_HEAP_AHEAD',
  'LARP_COPY_SLABS',
  'LARP_ONE_MAKER',
  'LARP_VIEW_SHAPES',
  'LARP_RECORD_SIDE',
  'LARP_RECORD_SIDE_PARTS',
  'LARP_VIEW_FINISH_GUARD',
]

interface QuickToggle {
  name: string
  label: string
  hint: string
}

const QUICK: Record<string, QuickToggle[]> = {
  world: [
    { name: 'LARP_WEATHER_FIX', label: 'weather', hint: 'weather and seasons move again' },
    { name: 'LARP_RAIN_FIX', label: 'rain', hint: 'rainy weather really rains' },
    { name: 'LARP_NATIVE_MODS', label: 'multiplayer', hint: 'experimental. sixm, fetched on first start. home in game opens the servers' },
  ],
  picture: [
    { name: 'LARP_HDR', label: 'hdr', hint: 'hdr10 output, for an hdr screen with hdr turned on in windows' },
    { name: 'LARP_RAY_TRACING', label: 'lighter rt', hint: 'lighter ray tracing. off = rt shadows back (slower)' },
    { name: 'LARP_UPSCALER', label: 'ray reconstruction', hint: 'cleaner rt reflections and shadows. costs a little fps' },
    { name: 'LARP_FIRST_PERSON', label: 'first person', hint: 'play from the eyes, also in the f10 menu' },
    { name: 'LARP_ULTRAWIDE_HUD', label: 'ultrawide hud', hint: 'hud in the screen corners. off if it looks stretched' },
  ],
  qol: [
    { name: 'LARP_KEEP_AWAKE', label: 'keep pc awake', hint: 'the pc and screen never sleep while the game runs' },
    { name: 'LARP_KEYBOARD_DRIVING', label: 'keyboard driving', hint: 'wasd drives, space handbrake' },
    { name: 'LARP_FLIGHT_KEYS', label: 'keyboard flying', hint: 'keyboard controls in the pilot seat' },
    { name: 'LARP_FLIGHT_MOUSE', label: 'mouse flying', hint: 'the mouse pitches and rolls planes and helis' },
    { name: 'LARP_LMB_MELEE', label: 'click to punch', hint: 'left click melees when unarmed' },
    { name: 'LARP_MOUSE_SWIPE', label: 'fast swipes', hint: 'quick mouse flicks are no longer dropped' },
    { name: 'LARP_KBM_RETURN', label: 'mouse takes over', hint: 'keyboard and mouse get control back when the pad rests' },
  ],
  pad: [
    { name: 'LARP_DS_HAPTICS', label: 'haptics', hint: 'dualsense audio haptics on the actuators' },
    { name: 'LARP_DS_TRIGGERS', label: 'triggers', hint: "the game's dualsense trigger effects" },
    { name: 'LARP_PAD_HIDES_CURSOR', label: 'hide pointer', hint: 'the mouse pointer hides while a pad is used' },
  ],
}

/* ---------------------------------------------------------------------------
 * easy mode: speed or looks. Three stops; each is a list of switches of the daily script.
 * A switch the script does not have at that moment is left out (the backend ignores it too),
 * and every value here is one the script itself names. "daily" puts these switches back.
 * ------------------------------------------------------------------------ */

type SpeedId = 'faster' | 'daily' | 'prettier'

const SPEED_OPS: Record<Exclude<SpeedId, 'daily'>, Op[]> = {
  faster: [
    { name: 'LARP_RAY_TRACING', on: true, val: '"reduced"' },
    { name: 'LARP_UPSCALER_SCALE', on: true, val: '"0.45"' },
    { name: 'LARP_DEPTH_PSO_WAIT', on: false },
    { name: 'LARP_TWIN_SKIP', on: true },
  ],
  prettier: [
    { name: 'LARP_RAY_TRACING', on: false },
    { name: 'LARP_UPSCALER_SCALE', on: true, val: '"0.5"' },
    { name: 'LARP_DEPTH_PSO_WAIT', on: true },
    { name: 'LARP_TWIN_SKIP', on: false },
    { name: 'LARP_HDR_METADATA', on: true },
  ],
}

const SPEED_STOPS: { id: SpeedId; label: string; hint: string; icon: string }[] = [
  { id: 'faster', label: 'faster', hint: 'more frames, a softer picture', icon: icons.bolt },
  { id: 'daily', label: 'daily', hint: 'the tested everyday setup', icon: icons.road },
  { id: 'prettier', label: 'prettier', hint: 'sharper shadows, fewer frames', icon: icons.gem },
]

const MAX_LOG_LINES = 8000
const MAX_HISTORY_LINES = 80000
const MODE_KEY = 'causeway.mode'
const GROUPED_KEY = 'causeway.grouped'
const HOME_MORE_KEY = 'causeway.homeMore'
const THEME_KEY = 'causeway.theme'
const UI_SCALE_KEY = 'causeway.uiScale'
const RAIL_KEY = 'causeway.railCollapsed'
const BG_KEY = 'causeway.bg'
const BG_SCRIM_KEY = 'causeway.bgScrim'
const app = document.querySelector<HTMLDivElement>('#app')!

/* state */
let snap: Snapshot | undefined
let tab: Tab = 'play'
let theme: Theme = loadTheme()
let busy = false
let starting = false
let notice: { text: string; error: boolean } | undefined
let paletteOpen = false
let tokensOpen = false
let colorSaveTimer: number | undefined
let copyFeedbackTimer: number | undefined
let switchSearch = ''
let changedOnly = false
let logLines: LogLine[] = []
let logFilter: LogFilter = 'all'
let logOffset: number | null = null
let logStamp: string | null = null
let logExists = false
let autoScroll = true
let mode: Mode = loadMode()
let runs: Run[] = []
let runsLoaded = false
let diffLines: DiffLine[] | undefined
let liveFps: number | null = null
let grouped = loadFlag(GROUPED_KEY, true)
/** the home shows the most used rows; the rest sit behind "more settings" */
let homeMore = loadFlag(HOME_MORE_KEY, false)
let railCollapsed = loadFlag(RAIL_KEY, false)
let menuOpen = false
let menuSig = ''
const closedGroups = new Set<string>(['new'])
/** what the console shows: 'live' follows the running game, else the name of a run's log */
let logSource = 'live'
let historyLines: LogLine[] = []
let historyLoading = false
let logSearch = ''
let profileDraft = ''

/* ============================================================================
 * utilities
 * ============================================================================ */

function el<T extends HTMLElement = HTMLElement>(id: string): T | null {
  return document.getElementById(id) as T | null
}

function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, ch => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  })[ch]!)
}

function short(name: string): string {
  return name.replace(/^LARP_/, '').toLowerCase()
}

function sw(name: string): SwitchView | undefined {
  return snap?.switches.find(s => s.name === name)
}

function isOn(name: string): boolean {
  return !!sw(name)?.eff.on
}

function variant(name: string, test: (val: string) => boolean): string | undefined {
  return sw(name)?.lines.find(l => test(l.val))?.val
}

const isStreamline = (v: string) => /'streamline'$/i.test(v)
const isNoStreamline = (v: string) => /'no-streamline'$/i.test(v)
const isPack = (v: string) => /shader-packs/i.test(v)

function running(): boolean {
  return !!snap?.running
}

function overrides(): SwitchView[] {
  return snap?.switches.filter(s => s.overridden) ?? []
}

/** everything that makes this launch differ from the daily one */
function changeCount(): number {
  return overrides().length + (snap?.seriesS ? 1 : 0) + (snap?.intro ? 1 : 0)
}

/** each thing that differs from daily, in the words of its row: "shader set: forks" */
function changeNames(): string[] {
  const out: string[] = []
  if (snap?.seriesS) out.push('console: series s')
  if (snap?.intro) out.push('intro video: on')
  for (const s of overrides()) {
    const f = featureOf(s)
    if (s.name === SHADER_SWITCH) {
      const cur = shaderOpts().find(o => o.current)
      out.push(`shader set: ${cur ? cur.label : 'off'}`)
    } else {
      out.push(`${f.label}: ${stateText(s, f, s.eff)}`)
    }
  }
  return out
}

/** "shader set: forks" for one change, "3 changes: a, b, c" for more, cut after `max` names */
function changeSummary(max = 3): string {
  const names = changeNames()
  if (!names.length) return ''
  if (names.length === 1) return names[0]
  const labels = names.map(n => n.split(':')[0])
  const more = labels.length - max
  return `${names.length} changes: ${labels.slice(0, max).join(', ')}${more > 0 ? ` +${more} more` : ''}`
}

function loadFlag(key: string, fallback: boolean): boolean {
  try {
    const v = localStorage.getItem(key)
    return v === null ? fallback : v === '1'
  } catch {
    return fallback
  }
}

function saveFlag(key: string, value: boolean): void {
  try {
    localStorage.setItem(key, value ? '1' : '0')
  } catch {
    // storage unavailable: the choice lasts for this session
  }
}

function loadMode(): Mode {
  try {
    return localStorage.getItem(MODE_KEY) === 'advanced' ? 'advanced' : 'easy'
  } catch {
    return 'easy'
  }
}

function plural(n: number, one: string, many = one + 's'): string {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`
}

/* ============================================================================
 * runs: what the logs in play\logs say about each session
 * ============================================================================ */

function duration(sec: number): string {
  if (sec < 60) return `${sec} s`
  const m = Math.round(sec / 60)
  if (m < 60) return `${m} min`
  return `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, '0')} min`
}

/** when a run ended, in local time: "today 17:18", "yesterday 20:21", "12-07 20:21" */
function runWhen(r: Run): string {
  const d = r.summary.ended ? new Date(r.summary.ended + 'Z') : null
  if (!d || Number.isNaN(d.getTime())) return r.latest ? 'latest' : r.label
  const pad = (n: number) => String(n).padStart(2, '0')
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime()
  const gap = Math.round((day(new Date()) - day(d)) / 86400000)
  if (gap === 0) return `today ${hm}`
  if (gap === 1) return `yesterday ${hm}`
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${hm}`
}

type Fact = { text: string; tone?: 'ok' | 'warn' | 'danger'; tip?: string }

/** a run in plain words; the exit code is not in the log, the way it ended is */
const CAUSE_TIPS: Record<string, string> = {
  'the graphics driver reset (a gpu crash)': 'try a lower render scale or frame cap, or go back to daily. a fresh gpu driver can help too.',
  'it ran out of memory': 'close other apps, or go back to daily: some experiments use more memory.',
  'the game layer stopped on an internal error (a panic)': 'open the console on this run for the line. going back to daily usually avoids it.',
  'the game crashed (access violation)': 'go back to daily, or roll back the exe in settings if it keeps happening.',
}

function runFacts(r: Run): Fact[] {
  const s = r.summary
  if (!s.started) {
    return [{ text: 'stopped before the game got going', tone: 'warn', tip: 'the log has only the start banner' }]
  }
  const facts: Fact[] = [{ text: duration(s.seconds) }]
  if (s.fps !== null) {
    facts.push({
      text: `about ${Math.round(s.fps)} fps`,
      tip: `typical game frames a second, before frame generation${s.fpsLow !== null ? `. slow stretches: ${Math.round(s.fpsLow)}` : ''}`,
    })
  }
  facts.push(
    s.freezes
      ? {
          text: plural(s.freezes, 'freeze'),
          tone: s.freezes > 20 ? 'warn' : undefined,
          tip: `5 second stretches with a frame of 250 ms or more. longest: ${Math.round(s.longestMs)} ms`,
        }
      : { text: 'no freezes', tone: 'ok', tip: 'no frame took 250 ms or more' },
  )
  if (s.errors) facts.push({ text: plural(s.errors, 'error'), tone: 'danger', tip: s.firstError })
  if (s.cleanEnd) facts.push({ text: 'closed normally', tone: 'ok' })
  else if (r.latest && running()) facts.push({ text: 'still running', tone: 'ok' })
  else if (s.cause) facts.push({ text: `crashed: ${s.cause}`, tone: 'danger', tip: CAUSE_TIPS[s.cause] ?? 'from the first crash sign in the log' })
  else facts.push({ text: 'did not close cleanly', tone: 'warn', tip: 'the log has no goodbye line: a crash, or the console window was closed' })
  return facts
}

function factsHtml(facts: Fact[]): string {
  return facts
    .map(f => `<span class="cw-fact${f.tone ? ' is-' + f.tone : ''}"${f.tip ? ` title="${esc(f.tip)}"` : ''}>${esc(f.text)}</span>`)
    .join('<span class="cw-fact-sep" aria-hidden="true">·</span>')
}

/* controller navigation (idea from vicestation by nicknrss, gpl-3.0): d-pad moves, a picks, b goes back,
 * lb/rb change page, y plays. only while this window has focus, never while the game runs. */
function startGamepad(): void {
  const held = new Set<number>()
  const focusables = (): HTMLElement[] =>
    [...document.querySelectorAll<HTMLElement>('button:not([disabled]), select:not([disabled]), input:not([disabled]), [tabindex="0"]')].filter(
      e => e.offsetParent !== null,
    )
  const move = (step: number) => {
    const list = focusables()
    if (!list.length) return
    const i = list.indexOf(document.activeElement as HTMLElement)
    const next = list[(i + step + list.length) % list.length]
    next.focus()
    next.scrollIntoView({ block: 'nearest' })
  }
  const page = (step: number) => {
    const navs = [...document.querySelectorAll<HTMLButtonElement>('.nav-item[data-tab]')].filter(b => b.offsetParent !== null)
    if (!navs.length) return
    const i = navs.findIndex(b => b.dataset.tab === tab)
    navs[(i + step + navs.length) % navs.length].click()
  }
  const press = (b: number) => {
    if (b === 0) (document.activeElement as HTMLElement | null)?.click()
    else if (b === 1) {
      const esc = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })
      document.activeElement?.dispatchEvent(esc)
      if (tab !== 'play') selectTab('play')
    } else if (b === 3) void launch()
    else if (b === 4) page(-1)
    else if (b === 5) page(1)
    else if (b === 12 || b === 14) move(-1)
    else if (b === 13 || b === 15) move(1)
  }
  window.setInterval(() => {
    if (!document.hasFocus() || running()) return held.clear()
    for (const pad of navigator.getGamepads?.() ?? []) {
      if (!pad || pad.mapping !== 'standard') continue
      for (const b of [0, 1, 3, 4, 5, 12, 13, 14, 15]) {
        const down = !!pad.buttons[b]?.pressed
        if (down && !held.has(b)) press(b)
        if (down) held.add(b)
        else held.delete(b)
      }
      return
    }
  }, 90)
}

/** when this launcher first saw the game running (0 = not running) */
let runStartedAt = 0

function liveTimeText(): string {
  return runStartedAt ? `playing for ${duration(Math.round((Date.now() - runStartedAt) / 1000))}` : ''
}

function lastRunHtml(): string {
  if (running()) {
    const fps = liveFps === null ? 'waiting for the first frames' : `${Math.round(liveFps)} fps right now`
    return `<span class="cw-last-label">now</span><span class="cw-fact is-ok" id="live-fps" title="game frames a second, before frame generation">${esc(fps)}</span><span class="cw-fact" id="live-time">${esc(liveTimeText())}</span>`
  }
  if (!runsLoaded) return `<span class="cw-last-label">last time</span><span class="cw-fact">reading the logs...</span>`
  const r = runs[0]
  if (!r) return `<span class="cw-last-label">last time</span><span class="cw-fact">no session yet. the first one shows up here.</span>`
  return runVerdictHtml(r)
}

/** the last session as one plain sentence, then one next step, all in text */
function runVerdictHtml(r: Run): string {
  const s = r.summary
  const log = `<button type="button" class="link-btn cw-see-run" data-action="see-run" title="open this session's log in the console">see the log</button>`
  const label = `<span class="cw-last-label" title="${esc(r.name)}">last time, ${esc(runWhen(r))}:</span>`
  if (!s.started) {
    return `${label}<span class="cw-fact is-warn">stopped before the game got going.</span><span class="cw-next">press play to try again, or</span>${log}`
  }
  const parts = [duration(s.seconds)]
  if (s.fps !== null) parts.push(`about ${Math.round(s.fps)} fps`)
  parts.push(s.freezes ? plural(s.freezes, 'freeze') : 'no freezes')
  let end = 'closed normally'
  let tone = ''
  let next = ''
  if (!s.cleanEnd) {
    if (s.cause) {
      end = `crashed: ${s.cause}`
      tone = 'danger'
      next = CAUSE_TIPS[s.cause] ?? 'the log has the first crash sign.'
    } else {
      end = 'did not close cleanly'
      tone = 'warn'
      next = 'a crash, or the console window was closed.'
    }
  }
  const errors = s.errors ? `<span class="cw-fact is-danger" title="${esc(s.firstError)}">${plural(s.errors, 'error')},</span>` : ''
  if (!next && !s.errors) next = s.freezes > 20 ? 'many freezes: try faster in speed or looks.' : 'nothing to fix.'
  return `${label}<span class="cw-verdict">${esc(parts.join(', '))}, <span class="cw-fact${tone ? ' is-' + tone : ''}">${esc(end)}.</span></span>${errors}${log}${next ? `<span class="cw-next">${esc(next)}</span>` : ''}`
}

let runsLoading = false
async function loadRuns(): Promise<void> {
  if (runsLoading) return
  runsLoading = true
  try {
    runs = await invoke<Run[]>('runs')
    runsLoaded = true
    for (const host of document.querySelectorAll<HTMLElement>('[data-last-run]')) host.innerHTML = lastRunHtml()
    if (tab === 'console' && mode === 'advanced') drawRunPicker()
  } catch {
    // the logs folder may not exist yet
    runsLoaded = true
  } finally {
    runsLoading = false
    const gpu = el('pc-gpu')
    if (gpu) gpu.textContent = gpuText()
    drawFacts()
    drawPlayTime()
  }
}

async function loadDiff(): Promise<void> {
  try {
    diffLines = await invoke<DiffLine[]>('diff')
  } catch {
    diffLines = []
  }
  const host = el('diff-host')
  if (host) host.innerHTML = diffHtml()
  const count = el('diff-count')
  if (count) count.textContent = diffCountText()
}

/* ============================================================================
 * notices
 * ============================================================================ */

/** tauri and windows errors in plain words: no "Error:" prefixes, no os error codes */
function friendly(text: unknown): string {
  return String(text)
    .replace(/^(error|uncaught \(in promise\)):\s*/i, '')
    .replace(/\s*\(os error \d+\)/gi, '')
    .replace(/access is denied\.?/i, 'windows said no (access denied). is the game or another window using it?')
    .trim()
}

let noticeTimer = 0
function setNotice(text?: unknown, error = false): void {
  window.clearTimeout(noticeTimer)
  notice = text === undefined || text === '' ? undefined : { text: error ? friendly(text) : String(text), error }
  // good news fades by itself; an error stays until it is dismissed
  if (notice && !error) {
    const shown = notice
    noticeTimer = window.setTimeout(() => {
      if (notice === shown) setNotice()
    }, 9000)
  }
  const host = el('notice')
  if (!host) return
  if (!notice) {
    host.hidden = true
    return
  }
  host.hidden = false
  host.classList.toggle('error', notice.error)
  host.innerHTML = `<span>${esc(notice.text)}</span>
    <button type="button" class="notice-close" data-action="dismiss-notice" aria-label="dismiss">${icons.close}</button>`
  host.scrollIntoView({ block: 'nearest', behavior: 'smooth' })
}

/* ============================================================================
 * theme (kept in the webview's local storage, not in launcher.json)
 * ============================================================================ */

function loadTheme(): Theme {
  try {
    const raw = localStorage.getItem(THEME_KEY)
    if (raw) {
      const t = JSON.parse(raw) as Theme
      if (t && typeof t.preset === 'string' && t.colors && typeof t.colors === 'object') return t
    }
  } catch {
    // a broken entry falls back to ember
  }
  return buildThemeForPreset('ember')
}

function saveTheme(): void {
  try {
    localStorage.setItem(THEME_KEY, JSON.stringify(theme))
  } catch {
    // storage unavailable: the theme lasts for this session
  }
}

function scheduleColorSave(): void {
  window.clearTimeout(colorSaveTimer)
  colorSaveTimer = window.setTimeout(saveTheme, 220)
}

/* ============================================================================
 * backend calls
 * ============================================================================ */

/** a saved choice that equals the daily value changes no line of the run copy: the diff shows
 * nothing for it, so it does not count as a change anywhere (rows, badges, counts). A name with
 * two active lines is the exception: there the choice does rewrite the script. */
function tidySnap(): void {
  for (const s of snap?.switches ?? []) {
    if (!s.overridden) continue
    const same = s.eff.on === s.def.on && (!s.eff.on || s.eff.val.toLowerCase() === s.def.val.toLowerCase())
    if (same && s.lines.filter(l => !l.off).length <= 1) s.overridden = false
  }
}

/** file names of the daily script and the layer exe, as found in the play folder */
function fileName(path: string | undefined, fallback: string): string {
  return path?.split(/[\\/]/).pop() || fallback
}
function scriptName(): string {
  return fileName(snap?.paths.src, 'launch.ps1')
}
function exeName(): string {
  return fileName(snap?.paths.exe, 'the layer exe')
}

async function reload(): Promise<void> {
  snap = await invoke<Snapshot>('load')
  tidySnap()
  if (snap.error) setNotice(snap.error, true)
}

// writes run one after another: a click made while one is saving waits its turn, never dropped
let applyChain: Promise<void> = Promise.resolve()
function apply(call: string, args: Record<string, unknown>): Promise<void> {
  const run = async (): Promise<void> => {
    busy = true
    try {
      snap = await invoke<Snapshot>(call, args)
      tidySnap()
    } catch (error) {
      setNotice(error, true)
    } finally {
      busy = false
    }
    redrawPreservingFocus()
    if (tab === 'profiles' && mode === 'advanced') void loadDiff()
  }
  applyChain = applyChain.then(run, run)
  return applyChain
}

function setSwitches(ops: Op[]): Promise<void> {
  return apply('set_switches', { ops: ops.map(o => ({ name: o.name, on: o.on, val: o.val ?? null })) })
}

let pendingRollback = ''
let pendingRestore = ''
let pendingApplyAll = false
let armed: { button: HTMLButtonElement; html: string } | null = null
let armTimer = 0

/** puts back any button waiting for its second click */
function disarmAll(): void {
  window.clearTimeout(armTimer)
  if (armed?.button.isConnected) {
    armed.button.classList.remove('is-armed')
    armed.button.innerHTML = armed.html
  }
  armed = null
  pendingDelete = ''
  pendingRollback = ''
  pendingRestore = ''
  pendingApplyAll = false
}

let closing = false
let closeArmed = false
let closeArmTimer = 0

/** the play button while the game runs: first click arms, second click closes the clean way */
async function closeGame(): Promise<void> {
  if (!closeArmed) {
    closeArmed = true
    updateChrome()
    window.clearTimeout(closeArmTimer)
    closeArmTimer = window.setTimeout(() => {
      closeArmed = false
      updateChrome()
    }, 3500)
    return
  }
  closeArmed = false
  window.clearTimeout(closeArmTimer)
  closing = true
  updateChrome()
  try {
    await invoke('close_game')
    setNotice('asked the game to close. it saves and shuts down in a few seconds.')
    window.setTimeout(() => {
      if (closing && running()) setNotice('still closing. the game is saving, give it a moment.')
    }, 20000)
    window.setTimeout(() => {
      // never stuck: after a minute the button is a close button again
      closing = false
      updateChrome()
    }, 60000)
  } catch (error) {
    closing = false
    updateChrome()
    setNotice(`could not close: ${friendly(error)}`, true)
  }
}

async function launch(): Promise<void> {
  if (running()) {
    await closeGame()
    return
  }
  starting = true
  updateChrome()
  try {
    await invoke('launch')
    setNotice('saves backed up, game started in its own console window. this window steps aside.')
    savesInfo = undefined
    window.setTimeout(() => void getCurrentWindow().minimize(), 400)
  } catch (error) {
    starting = false
    updateChrome()
    setNotice(`could not start: ${friendly(error)}`, true)
    return
  }
  window.setTimeout(() => {
    starting = false
    updateChrome()
  }, 6000)
}

async function pollStatus(): Promise<void> {
  if (!snap) return
  try {
    const st = await invoke<Status>('status')
    const changed = st.running !== snap.running || st.build !== snap.build
    const ended = snap.running && !st.running
    snap.running = st.running
    snap.build = st.build
    if (st.running) starting = false
    if (st.running && !runStartedAt) runStartedAt = Date.now()
    if (!st.running) runStartedAt = 0
    if (!st.running) liveFps = null
    // the daily script joins the log a moment after the game ends
    if (ended) {
      if (closing) setNotice('the game closed cleanly.')
      closing = false
      window.setTimeout(() => void loadRuns(), 2500)
      // the game is gone: bring the launcher back with the last session's summary
      const win = getCurrentWindow()
      void win.unminimize().then(() => win.setFocus()).catch(() => undefined)
    }
    if (st.srcStamp !== snap.srcStamp) {
      // the daily script changed under us: read it again
      await reload()
      redrawPreservingFocus()
      return
    }
    if (changed) {
      // an open dropdown would close under a redraw: only the chrome changes then
      const picking = document.activeElement?.tagName === 'SELECT'
      if (!picking && (tab === 'play' || tab === 'settings' || tab === 'profiles' || tab === 'setup')) redrawPreservingFocus()
      else updateChrome()
    }
  } catch {
    // the next tick tries again
  }
}

/* ============================================================================
 * chrome: rail, title, footer
 * ============================================================================ */

function playTitleHtml(): string {
  if (running()) return 'gta vi is <b>running</b>'
  if (starting) return 'starting <b>gta vi</b>'
  if (snap?.error) return 'not <b>ready</b>'
  return 'ready to <b>play</b>'
}

function pageTitleHtml(): string {
  switch (tab) {
    case 'play':
      return playTitleHtml()
    case 'switches':
      return 'all <b>switches</b>'
    case 'profiles':
      return 'profiles and <b>diff</b>'
    case 'setup':
      return 'pc <b>setup</b>'
    case 'console':
      return 'console'
    case 'settings':
      return 'settings'
  }
}

function pageMeta(): string {
  if (!snap) return ''
  switch (tab) {
    case 'play':
      if (snap.error) return 'the daily launcher script was not found, so there is nothing to start yet.'
      if (running()) return 'close the game to change these. the button down right closes it the clean way.'
      return mode === 'easy'
        ? 'pick what you like and press play. the tested daily setup is one click away.'
        : `choices go into a copy of ${scriptName()} at each start. the daily script stays as it is.`
    case 'switches':
      return `${snap.switches.length} switches in ${scriptName()}, read again whenever it changes.`
    case 'profiles':
      return 'named sets of choices, and the exact lines your launch changes in the daily script.'
    case 'console':
      return consoleMeta()
    case 'setup':
      return 'windows and driver settings that help the game. checks only read. a fix runs only from its button.'
    case 'settings':
      return 'older builds, saves, look and folders.'
  }
}

function updateChrome(): void {
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-tab]')) {
    if (!btn.classList.contains('nav-item')) continue
    const selected = btn.dataset.tab === tab
    btn.setAttribute('aria-selected', String(selected))
    btn.tabIndex = selected ? 0 : -1
    // easy mode keeps a short rail; the page being visited always stays in it
    btn.hidden = mode === 'easy' && !selected && !EASY_TABS.includes(btn.dataset.tab as Tab)
    btn.title = railCollapsed ? (btn.querySelector('.nav-label')?.textContent ?? '') : ''
  }
  const collapse = el('rail-collapse')
  if (collapse) {
    collapse.setAttribute('aria-pressed', String(railCollapsed))
    collapse.title = railCollapsed ? 'show the names again' : 'shrink the menu to icons'
    collapse.setAttribute('aria-label', collapse.title)
  }
  drawPlayTime()
  syncPlayMenu()
  const pill = el('nav-badge-switches')
  if (pill) {
    const n = overrides().length
    pill.hidden = n === 0
    pill.textContent = String(n)
  }
  const setupPill = el('nav-badge-setup')
  if (setupPill) {
    const n = pcTodo().length
    setupPill.hidden = n === 0
    setupPill.textContent = String(n)
    setupPill.title = `${plural(n, 'thing')} worth fixing`
  }
  const consoleDot = el('nav-dot-console')
  if (consoleDot) consoleDot.hidden = !running()

  const dot = el('rail-status-dot')
  const text = el('rail-status-text')
  if (dot && text) {
    dot.className = 'dot'
    text.title = ''
    if (!snap) {
      dot.classList.add('warn')
      text.textContent = 'reading the daily script...'
    } else if (snap.error) {
      dot.classList.add('danger')
      text.textContent = snap.needsSetup ? 'play folder not set' : `${scriptName()} not found`
    } else if (closing) {
      dot.classList.add('warn')
      text.textContent = 'closing. the game is saving...'
    } else if (running()) {
      dot.classList.add('live')
      text.textContent = liveFps === null ? 'gta vi is running' : `running · ${Math.round(liveFps)} fps`
    } else if (starting) {
      dot.classList.add('live')
      text.textContent = 'starting...'
    } else {
      dot.classList.add('ok')
      const sum = changeSummary()
      text.textContent = sum ? `ready to play · ${sum}` : 'ready to play'
      text.title = sum ? `differs from daily:\n${changeNames().join('\n')}` : ''
    }
  }

  const ver = el('rail-ver')
  if (ver && snap?.version) ver.textContent = `v${snap.version}`

  const title = el('topbar-title')
  const meta = el('topbar-meta')
  if (title) title.innerHTML = pageTitleHtml()
  if (meta) meta.textContent = pageMeta()

  const frame = el('app-frame')
  frame?.classList.toggle('mode-easy', mode === 'easy')
  frame?.classList.toggle('mode-advanced', mode === 'advanced')
  frame?.classList.toggle('is-home', tab === 'play')
  frame?.classList.toggle('is-live', running())
  frame?.classList.toggle('rail-collapsed', railCollapsed)
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-mode]')) {
    btn.setAttribute('aria-pressed', String(btn.dataset.mode === mode))
  }

  const playLocked = !snap || !!snap.error || starting || closing
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-action="play"]')) {
    btn.disabled = playLocked
    const label = closing
      ? 'closing...'
      : running()
        ? closeArmed ? 'sure? click again' : 'close game'
        : starting ? 'starting...' : 'play'
    const span = btn.querySelector('span')
    if (span) span.textContent = label
    btn.classList.toggle('is-close', running())
    btn.classList.toggle('is-running', running())
    btn.classList.toggle('is-armed', running() && closeArmed)
    const want = running() ? 'close' : 'play'
    if (btn.dataset.icon !== want) {
      btn.dataset.icon = want
      btn.querySelector('svg')?.remove()
      btn.insertAdjacentHTML('afterbegin', running() ? icons.close : icons.play)
    }
    btn.title = running()
      ? 'closes the game the clean way, like its own close button'
      : snap?.error ? `${scriptName()} not found` : 'your saves are copied to backups first'
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-rollback]')) {
    btn.disabled = running()
  }
  updatePaletteTrigger()
}

function updatePaletteTrigger(): void {
  const active = detectActivePreset(theme)
  const custom = hasCustomTokenOverrides(theme)
  const preset = getPreset(active)
  const resolved = resolveEffectiveTokens(theme)
  const nameEl = el('palette-trigger-name')
  const swatchesEl = el('palette-trigger-swatches')
  if (nameEl) nameEl.textContent = custom ? `${preset.name} (custom)` : preset.name
  if (swatchesEl) {
    swatchesEl.innerHTML = [resolved.bg, resolved.surface, resolved.accent]
      .map(c => `<span class="swatch-dot" style="background:${c}"></span>`)
      .join('')
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('.theme-chip[data-preset]')) {
    btn.setAttribute('aria-pressed', String(btn.dataset.preset === active && !custom))
  }
}

/* ============================================================================
 * shared controls
 * ============================================================================ */

function segmented(key: string, current: string, options: [string, string][], disabled = false): string {
  return `<div class="segmented" role="radiogroup" aria-label="${esc(key)}">${options
    .map(
      ([value, label]) =>
        `<button type="button" class="seg-btn" data-seg="${esc(key)}" data-val="${esc(value)}" aria-pressed="${current === value}"${disabled ? ' disabled' : ''}>${esc(label)}</button>`,
    )
    .join('')}</div>`
}

function toggle(attr: string, checked: boolean, disabled: boolean, id = ''): string {
  return `<label class="switch">
      <input type="checkbox"${id ? ` id="${esc(id)}"` : ''} ${attr}${checked ? ' checked' : ''}${disabled ? ' disabled' : ''}>
      <span class="switch-track"></span>
    </label>`
}

function quickRow(label: string, hint: string, control: string, opts: { dim?: boolean; tip?: string; mod?: boolean; warn?: boolean } = {}): string {
  return `
    <div class="quick-item${opts.dim ? ' is-dimmed' : ''}${opts.mod ? ' is-mod' : ''}"${opts.tip ? ` title="${esc(opts.tip)}"` : ''}>
      <div class="quick-copy">
        <span class="quick-label">${esc(label)}<span class="cw-mod" title="changed from daily"></span></span>
        <small class="quick-hint${opts.warn ? ' cw-warn' : ''}">${esc(hint)}</small>
      </div>
      <div class="quick-pair">${control}</div>
    </div>`
}

const ABSENT = 'not in the daily launcher right now'

/** a pill that turns one switch on or off; several pills of a row may be on at once */
function pillHtml(q: QuickToggle, plain: boolean): string {
  const s = sw(q.name)
  if (!s) {
    return `<button type="button" class="seg-btn cw-pill" aria-pressed="false" disabled title="${esc(short(q.name))}: ${ABSENT}">${esc(q.label)}</button>`
  }
  const tip = plain ? q.hint : `${q.hint}\n${q.name}${s.note ? `\n${s.note}` : ''}`
  return `<button type="button" class="seg-btn cw-pill${s.overridden ? ' is-mod' : ''}" data-pill="${esc(q.name)}" aria-pressed="${s.eff.on}"${running() ? ' disabled' : ''} title="${esc(tip)}">${esc(q.label)}</button>`
}

function pillRow(label: string, hint: string, items: QuickToggle[], plain: boolean): string {
  const have = items.filter(q => sw(q.name))
  return quickRow(
    label,
    have.length ? hint : ABSENT,
    `<div class="segmented cw-pills" role="group" aria-label="${esc(label)}">${items.map(q => pillHtml(q, plain)).join('')}</div>`,
    { dim: !have.length, mod: have.some(q => sw(q.name)!.overridden) },
  )
}

/* ============================================================================
 * play page
 * ============================================================================ */

function fgRowHtml(plain = false): string {
  const hasGen = !!sw('LARP_FRAME_GENERATOR')
  const hasDir = !!sw('LARP_STREAMLINE_DIR')
  const slOk = hasGen && !!variant('LARP_STREAMLINE_DIR', isStreamline)
  const fgOn = hasGen && isOn('LARP_FRAME_GENERATOR')
  const current = fgOn ? 'streamline' : 'ngx'
  const absent = !hasGen && !hasDir
  const hint = absent
    ? 'not in the daily launcher right now'
    : plain
      ? fgOn
        ? 'the newer way to add in-between frames'
        : 'the older way to add in-between frames'
      : fgOn
        ? 'streamline dlss-g with flip metering'
        : "the layer's own ngx path"
  const mod = !!sw('LARP_FRAME_GENERATOR')?.overridden || !!sw('LARP_STREAMLINE_DIR')?.overridden
  const lock = running()
  return quickRow(
    'frame generation',
    hint,
    `<div class="segmented" role="radiogroup" aria-label="frame generation">
      <button type="button" class="seg-btn" data-seg="fg" data-val="streamline" aria-pressed="${current === 'streamline'}"${!slOk || lock ? ' disabled' : ''}>${plain ? 'newer' : 'streamline'}</button>
      <button type="button" class="seg-btn" data-seg="fg" data-val="ngx" aria-pressed="${current === 'ngx'}"${absent || lock ? ' disabled' : ''}>${plain ? 'classic' : 'ngx'}</button>
    </div>`,
    { mod, dim: absent, tip: plain ? '' : 'LARP_FRAME_GENERATOR + LARP_STREAMLINE_DIR' },
  )
}

/** a switch with a few measured values as pills; `unset` is the pill for "no line" (the game's own default) */
function valueRow(name: string, label: string, hint: string, pills: [string, string][], unset: [string, string]): string {
  const s = sw(name)
  if (!s) return ''
  const cur = isOn(name) ? String(s.eff.val ?? '').replace(/"/g, '').trim().toLowerCase() : unset[0]
  const lock = running()
  return quickRow(
    label,
    hint,
    `<div class="segmented" role="radiogroup" aria-label="${esc(label)}">${[...pills, unset]
      .map(([v, l]) => `<button type="button" class="seg-btn" data-seg="val:${name}" data-val="${v}" aria-pressed="${cur === v.toLowerCase()}"${lock ? ' disabled' : ''}>${l}</button>`)
      .join('')}</div>`,
    { mod: !!s.overridden, tip: mode === 'easy' ? '' : name },
  )
}

/** the settings measured on this pc on 12-10, each a plain choice */
const VALUE_ROWS: { name: string; label: string; hint: string; pills: [string, string][]; unset: [string, string] }[] = [
  { name: 'LARP_FRAME_GENERATION', label: 'smoother motion', hint: 'frame generation adds in-between frames. 4x = up to 4 on screen per game frame, best on this rtx 50. in game = set it in the f10 menu', pills: [['2', '2x'], ['3', '3x'], ['4', '4x']], unset: ['f10', 'in game'] },
  { name: 'LARP_RT_PRESET', label: 'ray tracing cost', hint: 'fast measured +16% fps, picture checked', pills: [['fast', 'fast']], unset: ['normal', 'full'] },
  { name: 'LARP_REFLEX_SLEEP', label: 'reflex wait', hint: 'on keeps input lag low (50 ms). skip gives +9% fps but 92 ms lag', pills: [['0', 'skip']], unset: ['on', 'on'] },
  { name: 'LARP_DLSS_PRESET', label: 'dlss model', hint: 'k measured +15% fps on rtx 50. m is a touch sharper', pills: [['K', 'k (faster)']], unset: ['m', 'm (sharper)'] },
]

/** frames shown stays on the home; the other measured rows sit behind "more settings" */
const VALUE_ROW_CORE = 'LARP_FRAME_GENERATION'

function valueRowsHtml(core: boolean): string {
  return VALUE_ROWS.filter(r => (r.name === VALUE_ROW_CORE) === core)
    .map(r => valueRow(r.name, r.label, r.hint, r.pills, r.unset))
    .join('')
}

/* the shader sets: one per distinct LARP_SHADER_REPLACE line of the daily script, plus the test
 * folders under play\shader-packs (safe-guess, grp-*) that have no line. Only one is ever active:
 * a pick without a line of its own goes onto the active line of the run copy. */
function shaderOpts(): ShaderOpt[] {
  const s = sw(SHADER_SWITCH)
  return s ? shaderOptions(s, snap?.shaderPacks ?? []) : []
}

function shaderOptText(o: ShaderOpt, plain: boolean): string {
  if (plain) return o.easyLabel
  return o.warn ? `${o.label} (${o.warn})` : o.label
}

function shaderRow(plain: boolean): string {
  const s = sw(SHADER_SWITCH)
  const all = shaderOpts()
  const opts = plain ? easyShaderOptions(all) : all
  const title = plain ? 'shaders' : 'shader set'
  if (!s || opts.length < 2) {
    // easy mode: nothing to pick means no row at all
    if (plain) return ''
    return quickRow(title, 'only one shader set to pick right now', '', { dim: true })
  }
  const lock = running()
  const cur = all.find(o => o.current)
  const tipOf = (o: ShaderOpt) => [o.warn ? `known problem: ${o.warn}` : '', o.tip, plain ? '' : showVal(o.val)].filter(Boolean).join('\n')
  let control: string
  if (opts.length > 4) {
    // too many for a row of buttons
    control = `
      <div class="select-wrap cw-shader-select${cur?.warn ? ' is-warn' : ''}">
        <select class="select-native" data-shader-pick="1" aria-label="${title}"${lock ? ' disabled' : ''} title="${esc(cur ? tipOf(cur) : '')}">
          ${cur ? '' : '<option value="" selected disabled>off</option>'}
          ${opts.map(o => `<option value="${esc(o.val)}"${o.current ? ' selected' : ''} title="${esc(tipOf(o))}">${esc(shaderOptText(o, plain))}</option>`).join('')}
        </select>
        <span class="select-chevron">${icons.chevron}</span>
      </div>`
  } else {
    control = `<div class="segmented" role="radiogroup" aria-label="${title}">${opts
      .map(
        o =>
          `<button type="button" class="seg-btn${o.warn ? ' is-warn' : ''}" data-seg="shaders" data-val="${esc(o.val)}" aria-pressed="${o.current}" title="${esc(tipOf(o))}"${lock ? ' disabled' : ''}>${esc(shaderOptText(o, plain))}</button>`,
      )
      .join('')}</div>`
  }
  const hint = cur?.warn
    ? `${cur.label}: ${cur.warn}`
    : cur?.experimental
      ? 'a test set. compare the picture'
      : plain
        ? 'can change the picture'
        : 'one set at a time'
  return quickRow(title, hint, control, {
    mod: !!s.overridden,
    warn: !!cur?.warn,
    tip: plain ? '' : `${SHADER_SWITCH}\n${all.map(o => `${shaderOptText(o, false)}: ${showVal(o.val)}`).join('\n')}`,
  })
}

/* ---------------------------------------------------------------------------
 * the home: "ready to play", quick settings as rows of pills, a feature card, the daily bar and
 * the status line. The layout follows vodka's play page (see CREDITS.md, fourth pass). Easy and
 * advanced share it: easy says it in plain words and leaves out the rows for tinkering.
 * ------------------------------------------------------------------------ */

function seriesRow(): string {
  return quickRow(
    'console',
    'which xbox the game sees. daily is series x',
    segmented('series', snap?.seriesS ? 's' : 'x', [['s', 'series s'], ['x', 'series x']], running()),
    { mod: !!snap?.seriesS },
  )
}

function capRow(): string {
  const fps = snap?.frameRate ?? ''
  return quickRow(
    'frame cap',
    ['30', '40', '60'].includes(fps) ? 'frames a second the game aims for' : `options.ini says ${fps}`,
    segmented('fps', fps, [['30', '30'], ['40', '40'], ['60', '60']], running()),
  )
}

function speedRow(): string {
  const state = speedState()
  const usable = SPEED_NAMES.some(n => sw(n))
  const lock = running() || !usable
  const hint = !usable
    ? ABSENT
    : state === 'custom'
      ? 'your own mix, set in switches'
      : (SPEED_STOPS.find(st => st.id === state)?.hint ?? '')
  return quickRow(
    'speed or looks',
    hint,
    `<div class="segmented" role="radiogroup" aria-label="speed or looks">${SPEED_STOPS.map(
      st =>
        `<button type="button" class="seg-btn" data-speed="${st.id}" aria-pressed="${st.id === state}" title="${esc(st.hint)}"${lock ? ' disabled' : ''}>${st.label}</button>`,
    ).join('')}</div>`,
    { dim: !usable, mod: state !== 'daily' },
  )
}

function inputRow(): string {
  const kb = sw('LARP_KEYBOARD')
  return quickRow(
    'input',
    !kb ? ABSENT : kb.eff.on ? 'f2 frees the mouse pointer' : 'xbox or dualsense controller',
    segmented('input', kb?.eff.on ? 'kbm' : 'pad', [['pad', 'controller'], ['kbm', 'mouse + keys']], !kb || running()),
    { dim: !kb, mod: !!kb?.overridden },
  )
}

/* only when the daily script has its line */
function promptsRow(): string {
  const pr = sw('LARP_PROMPTS')
  if (!pr) return ''
  const val = pr.eff.on ? pr.eff.val.replace(/"/g, '').toLowerCase() : 'xbox'
  return quickRow(
    'button prompts',
    'which buttons the game shows',
    segmented('prompts', val === 'auto' ? 'live' : val, [['live', 'follow pad'], ['playstation', 'ps'], ['xbox', 'xbox']], running()),
    { mod: !!pr.overridden },
  )
}

function profileRow(plain: boolean): string {
  const list = snap?.profiles ?? []
  if (!list.length) {
    if (plain) return ''
    return quickRow(
      'profile',
      'no profile yet. a profile is a named set of choices',
      `<button type="button" class="link-btn" data-tab="profiles"><span>make one</span>${icons.arrowRight}</button>`,
    )
  }
  const active = list.find(p => p.active)
  const lock = running()
  return quickRow(
    'profile',
    active ? profileDesc(active) : 'a saved set of choices, back with one click',
    `<div class="segmented cw-pills" role="radiogroup" aria-label="profiles">${list
      .map(
        p =>
          `<button type="button" class="seg-btn" data-profile-apply="${esc(p.name)}" aria-pressed="${p.active}"${lock ? ' disabled' : ''} title="${esc(profileDesc(p))}">${esc(p.name)}</button>`,
      )
      .join('')}</div>`,
  )
}

function extrasRow(): string {
  const have = EXTRAS.filter(n => sw(n))
  const on = have.length > 0 && have.every(isOn)
  return quickRow(
    'extras',
    have.length ? `${have.length} perf switches and the view guard` : ABSENT,
    toggle('data-pack="extras"', on, !have.length || running()),
    { dim: !have.length, mod: have.some(n => sw(n)!.overridden), tip: have.map(short).join(', ') },
  )
}

/** the feature card under the rows: weather and rain, with a status dot */
function weatherCardHtml(plain: boolean): string {
  const names = ['LARP_WEATHER_FIX', 'LARP_RAIN_FIX'].filter(n => sw(n))
  const on = names.filter(isOn).length
  const all = names.length > 0 && on === names.length
  const sub = !names.length
    ? ABSENT
    : all
      ? 'the weather changes, and rain really rains'
      : on
        ? 'only one of the two fixes is on'
        : 'both fixes are off'
  const control = plain
    ? toggle('data-easy="weather"', all, !names.length || running())
    : `<div class="segmented cw-pills" role="group" aria-label="weather and rain">${QUICK.world.map(q => pillHtml(q, false)).join('')}</div>`
  const mod = names.some(n => sw(n)!.overridden)
  return `
    <div class="mfg-inline-bar cw-feature${mod ? ' is-mod' : ''}${names.length ? '' : ' is-dimmed'}">
      <div class="mfg-inline-info">
        <span class="dot ${all ? 'ok' : on ? 'warn' : 'hollow'}"></span>
        <span class="cw-feature-copy"><strong>weather and rain</strong><span class="mfg-inline-sub">${sub}</span></span>
      </div>
      <div class="mfg-inline-actions">${control}</div>
    </div>`
}

/** what differs from the tested daily setup, and the one click back */
function dailyBarHtml(plain: boolean): string {
  const n = changeCount()
  const live = running()
  const all = changeNames()
  const shown = all.slice(0, 3)
  const text = !n
    ? 'you are on the tested daily setup'
    : n === 1
      ? 'one thing differs from daily'
      : `<b>${n}</b> things differ from daily`
  const names = n
    ? `<span class="cw-changes-list" title="${esc(all.join('\n'))}">${shown.map(t => `<code>${esc(t)}</code>`).join('')}${
        all.length > shown.length ? `<span class="cw-ro">+${all.length - shown.length} more</span>` : ''
      }</span>`
    : ''
  return `
    <section class="cw-daily${n ? ' has-changes' : ''}" aria-label="daily setup">
      <div class="cw-daily-copy"><span class="cw-daily-text">${text}</span>${names}</div>
      <div class="cw-daily-actions">
        ${snap?.rollbacks.length ? `<button type="button" class="link-btn" data-action="older-builds" title="put an older ${exeName()} back">older build</button>` : ''}
        ${plain || !n ? '' : `<button type="button" class="link-btn" data-tab="profiles" title="the exact lines your launch changes">see the diff</button>`}
        <button type="button" class="btn sm cw-daily-btn" data-action="back-to-daily"${n && !live ? '' : ' disabled'} title="${live ? 'close the game first' : 'puts every choice back'}">${icons.revert}<span>back to daily</span></button>
      </div>
    </section>`
}

function gpuShort(gpu: string): string {
  return gpu.replace(/\b(nvidia|geforce|amd|radeon|intel\(r\)|intel|\(tm\)|\(r\)|graphics)\b/gi, '').replace(/\s+/g, ' ').trim().toLowerCase() || gpu.toLowerCase()
}

/** the status line of the home: gpu, build, play folder, pc checks */
function factsBarHtml(): string {
  if (!snap) return ''
  const gpu = runs.map(r => r.summary.gpu).find(Boolean)
  const gpuLine = gpu ? gpuShort(gpu) : runsLoaded ? 'gpu shows after the first start' : 'reading the logs...'
  const todo = pcTodo().length
  const total = pcChecks?.length ?? 0
  const pcLine = !pcChecks ? (pcLoading ? 'checking this pc...' : 'pc not checked yet') : todo ? `${todo} of ${plural(total, 'pc check')} worth fixing` : 'pc checks fine'
  const folder = snap.paths.play.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || snap.paths.play
  return `
    <span class="fact-item" title="${esc(gpu ? `${gpu}\nfrom the latest log` : 'the graphics card is read from the log of a session')}">
      <span class="dot ${gpu ? 'ok' : 'hollow'}"></span><span>${esc(gpuLine)}</span>
    </span>
    ${
      snap.rollbacks.length
        ? `<button type="button" class="fact-item clickable" data-action="older-builds" title="the build of ${exeName()} installed now. backups of older builds are in settings">
      ${icons.chip}<span>build ${esc(snap.build)}</span>
    </button>`
        : `<span class="fact-item" title="the build of ${exeName()}">${icons.chip}<span>build ${esc(snap.build)}</span></span>`
    }
    <button type="button" class="fact-item clickable" data-open="play" title="${esc(snap.paths.play)}">
      ${icons.folder}<span>${esc(folder.toLowerCase())}</span>
    </button>
    <button type="button" class="fact-item clickable" data-tab="setup" title="${todo ? `${plural(todo, 'thing')} worth fixing. open pc setup` : 'open pc setup'}">
      <span class="dot ${!pcChecks ? 'hollow' : todo ? 'warn' : 'ok'}"></span><span>${esc(pcLine)}</span>
    </button>`
}

function drawFacts(): void {
  const host = el('play-facts')
  if (host) host.innerHTML = factsBarHtml()
}

function renderPlay(): string {
  if (!snap) return `<div class="empty-state">reading launch-200-fix.ps1...</div>`
  if (snap.error) {
    return `
      <div class="play-stack cw-home">
        <section class="cw-daily is-broken" aria-label="not ready">
          <div class="cw-daily-copy"><span class="cw-daily-text">looked for it here</span><span class="cw-changes-list"><code>${esc(snap.paths.src)}</code></span></div>
          <div class="cw-daily-actions">
            <button type="button" class="btn sm" data-open="play">${icons.folder}<span>open the play folder</span></button>
          </div>
        </section>
      </div>`
  }
  const plain = mode === 'easy'
  const picture = plain
    ? QUICK.picture.filter(q => q.name !== 'LARP_RAY_TRACING')
    : QUICK.picture
  // the most used rows, always there
  const rows = [
    seriesRow(),
    capRow(),
    valueRowsHtml(true),
    pillRow('picture', plain ? 'hdr needs an hdr screen, turned on in windows' : 'more than one can be on', picture, plain),
    pillRow('play comforts', 'game quality of life. hover each for what it does', QUICK.qol, plain),
  ].join('')
  // the rest, behind "more settings"
  const more = [
    fgRowHtml(plain),
    valueRowsHtml(false),
    shaderRow(plain),
    speedRow(),
    inputRow(),
    plain ? '' : pillRow('controller', 'dualsense feedback, and the pointer while a pad is used', QUICK.pad, false),
    promptsRow(),
    plain
      ? ''
      : quickRow('intro video', 'off skips to the title screen', toggle('data-start="intro"', snap.intro, running()), { mod: snap.intro }),
    plain ? '' : extrasRow(),
    profileRow(plain),
  ].join('')
  const weather = weatherCardHtml(plain)
  const hidden = (more.match(/class="quick-item[^"]* is-mod/g) ?? []).length + (weather.includes('cw-feature is-mod') ? 1 : 0)
  const moreBtn = `
    <button type="button" class="cw-more" data-action="home-more" aria-expanded="${homeMore}">
      <span class="cw-more-chevron">${icons.chevron}</span>
      <span class="cw-more-label">${homeMore ? 'fewer settings' : 'more settings'}</span>
      <span class="cw-more-hint">${homeMore ? '' : 'frame generation, shaders, speed, input, weather'}</span>
      ${!homeMore && hidden ? `<span class="cw-more-count" title="changed from daily">${hidden} changed</span>` : ''}
    </button>`
  return `
    <div class="play-stack cw-home">
      <div class="cw-last cw-home-last" data-last-run>${lastRunHtml()}</div>
      <section class="quick-card" aria-label="quick settings">
        <div class="section-head">
          <h2 class="section-title">quick settings</h2>
          <button type="button" class="link-btn" data-action="all-settings" title="every switch of the daily script (ctrl+k)"><span>all switches</span>${icons.arrowRight}</button>
        </div>
        <div class="quick-grid">${rows}${homeMore ? more : ''}</div>
        ${moreBtn}
        ${homeMore ? weather : ''}
      </section>
      ${dailyBarHtml(plain)}
      <footer class="facts-bar" id="play-facts">${factsBarHtml()}</footer>
    </div>`
}

/* ============================================================================
 * speed or looks: the three stops of the home row
 * ============================================================================ */

const SPEED_NAMES = [...new Set([...SPEED_OPS.faster, ...SPEED_OPS.prettier].map(o => o.name))]

function opMatches(o: Op): boolean {
  const s = sw(o.name)
  if (!s) return true
  if (s.eff.on !== o.on) return false
  return !o.on || !o.val || s.eff.val.toLowerCase() === o.val.toLowerCase()
}

/** the ops of a stop: its own, and the daily value for every other switch the stops handle */
function speedOps(id: SpeedId): Op[] {
  const own = id === 'daily' ? [] : SPEED_OPS[id]
  const ops: Op[] = []
  for (const name of SPEED_NAMES) {
    const s = sw(name)
    if (!s) continue
    ops.push(own.find(o => o.name === name) ?? { name, on: s.def.on, val: s.def.val })
  }
  return ops
}

function speedState(): SpeedId | 'custom' {
  if (!SPEED_NAMES.some(n => sw(n)?.overridden)) return 'daily'
  for (const id of ['faster', 'prettier'] as const) if (speedOps(id).every(opMatches)) return id
  return 'custom'
}

async function applySpeed(id: SpeedId): Promise<void> {
  await setSwitches(speedOps(id))
}

/* ============================================================================
 * all switches page
 * ============================================================================ */

/* Each row is a FEATURE in plain words, not a script line: the toggle means "this is on", also
 * for the switches whose line turns something off (see features.ts). The line itself stays
 * visible, small, under the row. */

/** the picks of an enum row; the shader set also offers the folders without a line */
function rowChoices(s: SwitchView, f: Feature): Choice[] {
  if (s.name !== SHADER_SWITCH) return choicesOf(s, f.control)
  const choices: Choice[] = shaderOpts().map(o => ({
    label: o.warn ? `${o.label} (${o.warn})` : o.label,
    on: true,
    raw: o.val,
    warn: o.warn || undefined,
  }))
  choices.push({ label: 'off', on: false })
  return choicesOf(s, { kind: 'enum', choices })
}

/** the old row: the line's own on/off and value, for a switch this launcher does not know */
function rawControl(s: SwitchView, id: string, lock: boolean): string {
  const uniq: string[] = []
  for (const l of s.lines) if (!uniq.some(v => v.toLowerCase() === l.val.toLowerCase())) uniq.push(l.val)
  let value = ''
  if (uniq.length > 1) {
    const opts = [...uniq]
    if (!opts.some(v => v.toLowerCase() === s.eff.val.toLowerCase())) opts.push(s.eff.val)
    value = `
      <div class="select-wrap cw-val">
        <select class="select-native cw-mono" data-variant="${esc(s.name)}"${lock ? ' disabled' : ''} title="${esc(s.eff.val)}">
          ${opts.map(v => `<option value="${esc(v)}"${v.toLowerCase() === s.eff.val.toLowerCase() ? ' selected' : ''}>${esc(showVal(v))}</option>`).join('')}
        </select>
        <span class="select-chevron">${icons.chevron}</span>
      </div>`
  } else if (/^"[^"]*"$/.test(s.eff.val)) {
    value = `<input type="text" class="input cw-val cw-mono" data-value="${esc(s.name)}" value="${esc(showVal(s.eff.val))}" spellcheck="false" autocomplete="off"${lock ? ' disabled' : ''} title="${esc(s.eff.val)}">`
  } else {
    value = `<span class="cw-ro cw-mono" title="${esc(s.eff.val)}">${esc(showVal(s.eff.val))}</span>`
  }
  return `${value}<span class="cw-unit" title="turns the script line itself on or off">line</span>${toggle(`data-sw="${esc(s.name)}"`, s.eff.on, lock, id)}`
}

function featureControl(s: SwitchView, f: Feature, id: string, lock: boolean): string {
  const c = f.control
  const name = esc(s.name)
  const dis = lock ? ' disabled' : ''
  switch (c.kind) {
    case 'bool':
      return toggle(`data-feat="${name}"`, boolOn(c, s.eff), lock, id)
    case 'enum':
    case 'variants': {
      const all = rowChoices(s, f)
      const cur = choiceIndex(all, s.eff)
      if (all.length <= 4 && all.every(ch => ch.label.length <= 14)) {
        return `<div class="segmented cw-pick" role="radiogroup" aria-label="${esc(f.label)}">${all
          .map(
            (ch, i) =>
              `<button type="button" class="seg-btn${ch.warn ? ' is-warn' : ''}" data-feat-pick="${name}" data-val="${i}" aria-pressed="${i === cur}"${dis}>${esc(ch.label)}</button>`,
          )
          .join('')}</div>`
      }
      return `
        <div class="select-wrap cw-val cw-wide${all[cur]?.warn ? ' is-warn' : ''}">
          <select class="select-native" id="${esc(id)}" data-feat-select="${name}"${dis}>
            ${all.map((ch, i) => `<option value="${i}"${i === cur ? ' selected' : ''}>${esc(ch.label)}</option>`).join('')}
          </select>
          <span class="select-chevron">${icons.chevron}</span>
        </div>`
    }
    case 'number': {
      const shown = numberShown(c, s.eff)
      if (c.slider && c.min !== undefined && c.max !== undefined) {
        return `
          <div class="cw-slider">
            <input type="range" id="${esc(id)}" data-feat-num="${name}" min="${c.min}" max="${c.max}" step="${c.step ?? 1}" value="${esc(shown)}"${dis}>
            <output class="cw-num-out cw-mono" data-out="${name}" data-unit="${esc(c.unit)}">${esc(shown)} ${esc(c.unit)}</output>
          </div>`
      }
      return `
        <div class="cw-num">
          <input type="text" inputmode="decimal" class="input cw-val cw-mono" id="${esc(id)}" data-feat-num="${name}" value="${esc(s.eff.on ? unq(s.eff.val) : '')}"
            placeholder="${esc(c.unset ?? '')}" spellcheck="false" autocomplete="off"${dis}>
          <span class="cw-unit">${esc(c.unit)}</span>
        </div>`
    }
    case 'text':
      return `<input type="text" class="input cw-val cw-wide cw-mono" id="${esc(id)}" data-feat-text="${name}" value="${esc(s.eff.on ? unq(s.eff.val) : '')}"
        placeholder="${esc(c.unset ?? '')}" spellcheck="false" autocomplete="off"${dis}>`
    case 'path':
      return `<span class="cw-ro cw-mono" title="${esc(s.eff.val)}\nset by the script, not changed here">${esc(s.eff.on ? showVal(s.eff.val) : 'not set')}</span>`
    default:
      return rawControl(s, id, lock)
  }
}

/** the daily state in the row's own words (the shader set by the names of its picker) */
function dailyText(s: SwitchView, f: Feature): string {
  if (f.control.kind === 'enum' || f.control.kind === 'variants') {
    const all = rowChoices(s, f)
    const at = choiceIndex(all, s.def)
    if (at >= 0) return all[at].label
  }
  return stateText(s, f, s.def)
}

function switchRowHtml(s: SwitchView): string {
  const f = featureOf(s)
  const c = f.control
  const id = 'sw-' + s.name
  const lock = running()
  const off = c.kind === 'bool' ? !boolOn(c, s.eff) : c.kind === 'raw' ? !s.eff.on : false
  const home = GROUPS.find(g => g.id === f.home)?.label ?? ''
  const chips =
    (f.isNew ? `<span class="cw-chip is-new" title="${f.known ? 'added to the script lately' : 'this launcher does not know it yet: shown as its script line'}">new</span>` : '') +
    (f.isNew && f.known && home ? `<span class="cw-chip">${esc(home)}</span>` : '')
  const tip = `${s.name}${s.note ? `\n${s.note}` : ''}`
  return `
    <div class="setting-row cw-sw ${s.overridden ? 'is-modified' : ''} ${off ? 'is-off' : ''}" data-row-key="${esc(s.name)}">
      <div class="setting-info" title="${esc(tip)}">
        <div class="setting-label-row">
          <label class="setting-label" for="${esc(id)}">${esc(f.label)}</label>
          ${chips}
          <span class="mod-dot" title="changed from daily"></span>
          ${s.overridden ? `<span class="cw-was">daily: ${esc(dailyText(s, f))}</span>` : ''}
        </div>
        <p class="setting-desc">${esc(f.hint)}</p>
        <p class="cw-line cw-mono">${esc(lineText(s.name, s.eff))}</p>
      </div>
      <div class="setting-control-cell">
        <button type="button" class="btn sm icon-only ghost revert-btn" data-reset="${esc(s.name)}"
          title="back to daily" aria-label="reset ${esc(f.label)}"${lock ? ' disabled' : ''}>${icons.revert}</button>
        ${featureControl(s, f, id, lock)}
      </div>
    </div>`
}

/** the line state a control asks for; null when what was typed is not usable */
function featureOp(name: string, input: { checked?: boolean; pick?: number; text?: string }): Op | null {
  const s = sw(name)
  if (!s) return null
  const f = featureOf(s)
  const c = f.control
  if (c.kind === 'bool' && input.checked !== undefined) return boolOp(name, c, input.checked)
  if ((c.kind === 'enum' || c.kind === 'variants') && input.pick !== undefined) {
    const ch = rowChoices(s, f)[input.pick]
    return ch ? choiceOp(name, ch) : null
  }
  if (c.kind === 'number' && input.text !== undefined) return numberOp(name, c, input.text)
  if (c.kind === 'text' && input.text !== undefined) return textOp(name, c, input.text)
  return null
}

async function setFeature(name: string, input: { checked?: boolean; pick?: number; text?: string }): Promise<void> {
  const op = featureOp(name, input)
  if (op) await setSwitches([op])
  // what was typed is refused, or the redraw was held back because another field is being typed
  // in (tab from one field to the next): draw the list now and give that field its focus back
  const active = document.activeElement
  const typing = active instanceof HTMLInputElement && active.type === 'text' && active.id.startsWith('sw-')
  if (!op || typing) {
    drawSwitchList()
    if (typing) el(active.id)?.focus({ preventScroll: true })
  }
}

function switchListHtml(): string {
  if (!snap) return ''
  const words = switchSearch.toLowerCase().trim().split(/\s+/).filter(Boolean)
  const rows = snap.switches
    .map(s => ({ s, f: featureOf(s) }))
    .filter(({ s, f }) => {
      if (changedOnly && !s.overridden) return false
      if (!words.length) return true
      const groups = GROUPS.filter(g => g.id === f.group || g.id === f.home).map(g => g.label).join(' ')
      const hay = `${f.label} ${f.hint} ${groups} ${f.isNew ? 'new' : ''} ${s.name} ${short(s.name)} ${s.note} ${s.lines.map(l => l.val).join(' ')}`.toLowerCase()
      return words.every(w => hay.includes(w))
    })
  if (!rows.length) {
    return `<div class="empty-state">${
      changedOnly && !words.length
        ? 'nothing changed from daily. every switch is as the script has it.'
        : `no switch matches "${esc(switchSearch.trim())}". try a word from its name or its description.`
    }</div>`
  }
  if (!grouped) return `<div class="flat-rows">${rows.map(r => switchRowHtml(r.s)).join('')}</div>`
  const filtering = words.length > 0 || changedOnly
  return GROUPS.map(g => {
    const mine = rows.filter(r => r.f.group === g.id)
    if (!mine.length) return ''
    const changed = mine.filter(r => r.s.overridden).length
    const open = filtering || !closedGroups.has(g.id)
    return `
      <section class="cw-group${open ? ' is-open' : ''}">
        <button type="button" class="cw-group-head" data-group="${g.id}" aria-expanded="${open}"${filtering ? ' disabled' : ''}>
          <span class="cw-group-chevron">${icons.chevron}</span>
          <span class="cw-group-title">${g.label}</span>
          <span class="cw-group-hint">${g.hint}</span>
          ${changed ? `<span class="nav-pill" title="changed from daily">${changed}</span>` : ''}
          <span class="cw-group-count">${mine.length}</span>
        </button>
        ${open ? `<div class="flat-rows">${mine.map(r => switchRowHtml(r.s)).join('')}</div>` : ''}
      </section>`
  }).join('')
}

function renderSwitches(): string {
  if (!snap) return `<div class="empty-state">reading launch-200-fix.ps1...</div>`
  const n = overrides().length
  return `
    <div class="settings-shell">
      <div class="adv-search-row cw-sticky-tools">
        <div class="search-wrap">
          <span class="search-icon">${icons.search}</span>
          <input type="text" class="input" id="switch-search" value="${esc(switchSearch)}"
            placeholder="find a switch (ctrl+k)" autocomplete="off" spellcheck="false" aria-label="filter switches">
          <button type="button" class="search-clear" data-action="clear-search" aria-label="clear"${switchSearch ? '' : ' hidden'}>${icons.close}</button>
        </div>
        <div class="cw-tools">
          <button type="button" class="filter-pill" data-action="changed-only" aria-pressed="${changedOnly}">
            <span>changed</span><span class="filter-pill-count" id="changed-count">${n}</span>
          </button>
          <button type="button" class="filter-pill" data-action="toggle-grouped" aria-pressed="${grouped}" title="group the switches by what they are for"><span>grouped</span></button>
          <button type="button" class="btn sm ghost" id="switches-reset" data-action="reset-all"${n && !running() ? '' : ' disabled'}>${icons.revert}<span>back to daily</span></button>
        </div>
      </div>
      <div id="switch-list">${switchListHtml()}</div>
    </div>`
}

function drawSwitchList(): void {
  const host = el('switch-list')
  if (host) host.innerHTML = switchListHtml()
  const count = el('changed-count')
  if (count) count.textContent = String(overrides().length)
  const reset = el<HTMLButtonElement>('switches-reset')
  if (reset) reset.disabled = !overrides().length || running()
}

/* ============================================================================
 * profiles and diff page
 * ============================================================================ */

const PROFILE_IDEAS = ['fps', 'pretty', 'debug']
let pendingDelete = ''

function profileDesc(p: { count: number; missing: number; seriesS: boolean; intro: boolean }): string {
  const parts = [p.count ? `${plural(p.count, 'switch', 'switches')} changed` : 'the daily launcher as it is']
  if (p.seriesS) parts.push('as a series s')
  if (p.intro) parts.push('with the intro')
  if (p.missing) parts.push(`${p.missing} not in the script now, left out`)
  return parts.join(' · ')
}

function diffHtml(): string {
  if (!snap) return ''
  if (!diffLines) return `<div class="empty-state">comparing with the daily script...</div>`
  const flags: [string, string][] = []
  if (snap.seriesS) flags.push(['-SeriesS', 'the game sees an xbox series s'])
  if (snap.intro) flags.push(['-Intro', 'keeps the intro video'])
  if (!diffLines.length && !flags.length) {
    return `<div class="empty-state cw-same">${icons.check}<span>your launch is the daily script, line for line.</span></div>`
  }
  const rows = diffLines
    .map(
      d => `
      <div class="cw-diff-row">
        <span class="cw-diff-no" title="line ${d.line} of launch-200-fix.ps1">${d.line}</span>
        <div class="cw-diff-lines">
          <div class="cw-diff-del" title="${esc(d.before)}">${esc(d.before)}</div>
          <div class="cw-diff-add" title="${esc(d.after)}">${esc(d.after)}</div>
        </div>
      </div>`,
    )
    .join('')
  const args = flags
    .map(
      ([flag, why]) => `
      <div class="cw-diff-row">
        <span class="cw-diff-no" title="passed to the script">args</span>
        <div class="cw-diff-lines"><div class="cw-diff-add">${esc(flag)}<span class="cw-diff-why">${esc(why)}</span></div></div>
      </div>`,
    )
    .join('')
  return `<div class="cw-diff" role="table" aria-label="lines that differ">${rows}${args}</div>`
}

function diffCountText(): string {
  if (!diffLines || !snap) return ''
  const n = diffLines.length + (snap.seriesS ? 1 : 0) + (snap.intro ? 1 : 0)
  return n ? plural(n, 'difference') : 'no difference'
}

function diffText(): string {
  const out: string[] = [`--- ${scriptName()} (daily)`, '+++ _launcher-run.ps1 (your launch)']
  for (const d of diffLines ?? []) out.push(`@@ line ${d.line} @@`, `- ${d.before}`, `+ ${d.after}`)
  if (snap?.seriesS) out.push('+ args: -SeriesS')
  if (snap?.intro) out.push('+ args: -Intro')
  return out.join('\n') + '\n'
}

function renderProfiles(): string {
  if (!snap) return `<div class="empty-state">reading launch-200-fix.ps1...</div>`
  const lock = running()
  const list = snap.profiles
  const ideas = PROFILE_IDEAS.filter(i => !list.some(p => p.name.toLowerCase() === i))
  const rows = list.length
    ? list
        .map(
          p => `
        <div class="setting-row cw-profile${p.active ? ' is-active' : ''}">
          <div class="setting-info">
            <div class="setting-label-row">
              <span class="setting-label">${esc(p.name)}</span>
              ${p.active ? '<span class="cw-tag">in use</span>' : ''}
            </div>
            <p class="setting-desc" title="${esc(p.names.map(short).join(', '))}">${esc(profileDesc(p))}</p>
          </div>
          <div class="setting-control-cell">
            <button type="button" class="btn sm${p.active ? '' : ' primary'}" data-profile-apply="${esc(p.name)}"${lock || p.active ? ' disabled' : ''} title="${lock ? 'close the game first' : 'make these the choices for the next start'}">use</button>
            <button type="button" class="btn sm ghost" data-profile-save="${esc(p.name)}"${p.active ? ' disabled' : ''} title="store the choices as they are now under this name">update</button>
            <button type="button" class="btn sm ghost cw-del${pendingDelete === p.name ? ' is-armed' : ''}" data-profile-delete="${esc(p.name)}" title="delete this profile" aria-label="delete ${esc(p.name)}">${
              pendingDelete === p.name ? '<span>delete?</span>' : icons.trash
            }</button>
          </div>
        </div>`,
        )
        .join('')
    : `<div class="empty-state cw-empty-left">no profile yet. set the switches the way you like, give that a name here, and get it back with one click later.</div>`
  const any = changeCount() > 0
  return `
    <div class="settings-shell">
      <div class="adv-section cw-first">
        <h3 class="adv-section-title">profiles</h3>
        <div class="cw-profile-new">
          <input type="text" class="input" id="profile-name" value="${esc(profileDraft)}" maxlength="32"
            placeholder="name the current choices" autocomplete="off" spellcheck="false" aria-label="profile name">
          <button type="button" class="btn primary" data-action="save-profile">${icons.plus}<span>save as profile</span></button>
          ${ideas.map(i => `<button type="button" class="filter-pill" data-profile-idea="${i}" title="use this name">${i}</button>`).join('')}
        </div>
        <div class="flat-rows">${rows}</div>
      </div>
      <div class="adv-section">
        <div class="cw-section-row">
          <h3 class="adv-section-title">your launch vs the daily script</h3>
          <span class="cw-ro" id="diff-count">${diffCountText()}</span>
          <button type="button" class="btn sm ghost" data-action="copy-diff"${any ? '' : ' disabled'}>${icons.copy}<span>copy</span></button>
          <button type="button" class="btn sm ghost" data-action="back-to-daily"${any && !lock ? '' : ' disabled'}>${icons.revert}<span>back to daily</span></button>
        </div>
        <div id="diff-host">${diffHtml()}</div>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">compare two setups</h3>
        <p class="cw-note">save each setup as a profile. play the same stretch for a few minutes with one, close the game, then with the other.
          in the console, pick the two runs from the list: each shows its typical fps, slow stretches and freezes. causeway never starts a benchmark by itself.</p>
      </div>
    </div>`
}

/* ============================================================================
 * console page: the live log, or one of the runs kept in play\logs
 * ============================================================================ */

const TRACE_RX = /^(\d{4}-\d\d-\d\dT[\d:.]+Z?)\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s+(?:([\w:]+):\s)?(.*)$/

function parseLog(raw: string): LogLine {
  const m = TRACE_RX.exec(raw)
  if (!m) return { time: '', level: 'out', target: '', text: raw }
  const d = new Date(m[1])
  const pad = (n: number) => String(n).padStart(2, '0')
  const time = Number.isNaN(d.getTime())
    ? m[1].slice(11, 19)
    : `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
  const lv = m[2]
  const level = lv === 'ERROR' ? 'error' : lv === 'WARN' ? 'warn' : lv === 'INFO' ? 'info' : 'debug'
  return { time, level, target: m[3] ?? '', text: m[4] }
}

function shownLines(): LogLine[] {
  return logSource === 'live' ? logLines : historyLines
}

function searchNeedle(): string {
  return logSearch.trim().toLowerCase()
}

function inSearch(l: LogLine, q: string): boolean {
  return !q || l.text.toLowerCase().includes(q) || l.target.toLowerCase().includes(q)
}

function inLevel(l: LogLine): boolean {
  if (logFilter === 'all') return true
  if (logFilter === 'info') return l.level === 'info' || l.level === 'debug' || l.level === 'out'
  return l.level === logFilter
}

function inFilter(l: LogLine): boolean {
  return inLevel(l) && inSearch(l, searchNeedle())
}

/** counts per level among the lines the search keeps */
function logCounts(): Record<LogFilter, number> {
  const q = searchNeedle()
  const c = { all: 0, info: 0, warn: 0, error: 0 }
  for (const l of shownLines()) {
    if (!inSearch(l, q)) continue
    c.all++
    if (l.level === 'warn') c.warn++
    else if (l.level === 'error') c.error++
    else c.info++
  }
  return c
}

function appendMarked(parent: HTMLElement, text: string, q: string): void {
  if (!q) {
    parent.append(document.createTextNode(text))
    return
  }
  const low = text.toLowerCase()
  let from = 0
  for (let hits = 0; hits < 20; hits++) {
    const at = low.indexOf(q, from)
    if (at < 0) break
    if (at > from) parent.append(document.createTextNode(text.slice(from, at)))
    const mark = document.createElement('mark')
    mark.textContent = text.slice(at, at + q.length)
    parent.append(mark)
    from = at + q.length
  }
  if (from < text.length) parent.append(document.createTextNode(text.slice(from)))
}

function logRow(line: LogLine, q: string): HTMLDivElement {
  const row = document.createElement('div')
  row.className = 'log-row'
  row.dataset.level = line.level
  const time = document.createElement('span')
  time.className = 'log-time'
  time.textContent = line.time
  const src = document.createElement('span')
  src.className = 'log-src'
  src.textContent = line.level === 'error' ? 'err' : line.level === 'debug' ? 'dbg' : line.level
  const msg = document.createElement('span')
  msg.className = 'log-msg'
  if (line.target) {
    const t = document.createElement('span')
    t.className = 'log-target'
    appendMarked(t, line.target.replace(/^larp_/, '').replace(/::/g, ' ') + '  ', q)
    msg.append(t)
  }
  appendMarked(msg, line.text, q)
  row.append(time, src, msg)
  return row
}

function consoleMeta(): string {
  const n = shownLines().length.toLocaleString()
  if (logSource !== 'live') {
    if (historyLoading) return `reading ${logSource}...`
    return `play\\logs\\${logSource} · ${n} lines${shownLines().length >= MAX_HISTORY_LINES ? ' (the last ones)' : ''}`
  }
  return logExists ? `live · play\\logs\\play.log · ${n} lines` : 'no play.log yet. it appears once the game starts.'
}

function selectedRun(): Run | undefined {
  return logSource === 'live' ? runs.find(r => r.latest) : runs.find(r => r.name === logSource)
}

function runOptionsHtml(): string {
  const opt = (value: string, label: string) =>
    `<option value="${esc(value)}"${value === logSource ? ' selected' : ''}>${esc(label)}</option>`
  return (
    opt('live', 'live · follows the game') +
    runs
      .map(r => {
        const s = r.summary
        const bits = [r.latest ? `latest run · ${runWhen(r)}` : runWhen(r)]
        if (s.started) bits.push(duration(s.seconds))
        else bits.push('no start')
        if (s.fps !== null) bits.push(`${Math.round(s.fps)} fps`)
        if (s.errors) bits.push(plural(s.errors, 'error'))
        return opt(r.name, bits.join(' · '))
      })
      .join('')
  )
}

function runStripHtml(): string {
  const r = selectedRun()
  if (!r) return `<span class="cw-fact">${runsLoaded ? 'no run in play\\logs yet.' : 'reading the logs...'}</span>`
  const s = r.summary
  const more: Fact[] = []
  if (s.fpsLow !== null) more.push({ text: `slow stretches ${Math.round(s.fpsLow)} fps`, tip: 'the 10th percentile of the fps lines' })
  if (s.warns) more.push({ text: plural(s.warns, 'warning'), tone: 'warn' })
  return `<span class="cw-last-label" title="${esc(r.name)}">${esc(r.latest ? 'latest run' : runWhen(r))}</span>${factsHtml([...runFacts(r), ...more])}`
}

function drawRunPicker(): void {
  const pick = el<HTMLSelectElement>('run-pick')
  if (pick && document.activeElement !== pick) pick.innerHTML = runOptionsHtml()
  const strip = el('run-strip')
  if (strip) strip.innerHTML = runStripHtml()
}

function renderConsole(): string {
  const c = logCounts()
  const pill = (id: LogFilter, label: string) =>
    `<button type="button" class="filter-pill" data-log-filter="${id}" aria-pressed="${logFilter === id}">
      <span>${label}</span><span class="filter-pill-count" id="log-count-${id}">${c[id]}</span>
    </button>`
  return `
    <div class="console-shell">
      <div class="console-toolbar cw-console-top">
        <div class="select-wrap cw-run-pick" title="the live log, or a run kept in play\\logs">
          <select class="select-native" id="run-pick" aria-label="which run">${runOptionsHtml()}</select>
          <span class="select-chevron">${icons.chevron}</span>
        </div>
        <div class="search-wrap cw-log-search">
          <span class="search-icon">${icons.search}</span>
          <input type="text" class="input" id="log-search" value="${esc(logSearch)}" placeholder="search this log (ctrl+f)"
            autocomplete="off" spellcheck="false" aria-label="search the log">
          <button type="button" class="search-clear" data-action="clear-log-search" aria-label="clear"${logSearch ? '' : ' hidden'}>${icons.close}</button>
        </div>
        <div class="console-actions">
          <button type="button" class="btn sm icon-only" data-action="prev-error" title="previous error (shift+f8)" aria-label="previous error">${icons.up}</button>
          <button type="button" class="btn sm" data-action="next-error" title="next error, or warning when there is no error (f8)">${icons.down}<span>errors</span></button>
        </div>
      </div>
      <div class="console-toolbar">
        <div class="pill-bar" role="group" aria-label="log filter">
          ${pill('all', 'all')}${pill('info', 'info')}${pill('warn', 'warnings')}${pill('error', 'errors')}
        </div>
        <div class="console-actions">
          <button type="button" class="filter-pill" id="toggle-autoscroll" data-action="toggle-autoscroll" aria-pressed="${autoScroll}" title="stay at the newest line"><span>follow</span></button>
          <button type="button" class="btn sm" data-action="copy-logs" title="copy the lines shown">${icons.copy}<span>copy</span></button>
          <button type="button" class="btn sm" data-action="open-logs" title="open play\\logs">${icons.folder}<span>logs</span></button>
        </div>
      </div>
      <div class="cw-run-strip cw-last" id="run-strip">${runStripHtml()}</div>
      <div class="console-surface">
        <div class="console-output" id="log-console" role="log" aria-label="log" tabindex="0"></div>
        <button type="button" class="btn sm primary jump-latest" id="jump-latest" data-action="jump-latest" hidden>jump to latest</button>
      </div>
    </div>`
}

function appendConsole(lines: LogLine[], reset = false): void {
  const output = el('log-console')
  if (!output) return
  const q = searchNeedle()
  let matching = lines.filter(inFilter)
  if (matching.length > MAX_LOG_LINES) matching = matching.slice(matching.length - MAX_LOG_LINES)
  if (reset) {
    output.replaceChildren()
    if (!matching.length) {
      const why = historyLoading
        ? 'reading the log...'
        : shownLines().length
          ? q
            ? `nothing matches "${logSearch.trim()}" here.`
            : 'nothing here for this filter.'
          : logSource === 'live'
            ? logExists
              ? 'the log is empty so far.'
              : 'no play.log yet. it fills while the game runs.'
            : 'this log is empty.'
      const empty = document.createElement('div')
      empty.className = 'console-empty'
      empty.textContent = why
      output.append(empty)
      return
    }
  } else {
    if (!matching.length) return
    output.querySelector('.console-empty')?.remove()
  }
  const frag = document.createDocumentFragment()
  for (const l of matching) frag.append(logRow(l, q))
  output.append(frag)
  while (output.childElementCount > MAX_LOG_LINES) output.firstElementChild?.remove()
  if (autoScroll) {
    output.scrollTop = output.scrollHeight
    const jump = el('jump-latest')
    if (jump) jump.hidden = true
  }
}

function redrawConsole(): void {
  appendConsole(shownLines(), true)
  updateConsoleCounts()
}

function updateConsoleCounts(): void {
  const c = logCounts()
  for (const k of Object.keys(c) as LogFilter[]) {
    const n = el('log-count-' + k)
    if (n) n.textContent = String(c[k])
  }
  if (tab === 'console' && mode === 'advanced') {
    const meta = el('topbar-meta')
    if (meta) meta.textContent = pageMeta()
  }
}

async function selectRun(name: string): Promise<void> {
  logSource = name
  historyLines = []
  if (name === 'live') {
    historyLoading = false
    autoScroll = true
    el('toggle-autoscroll')?.setAttribute('aria-pressed', 'true')
    drawRunPicker()
    redrawConsole()
    return
  }
  historyLoading = true
  autoScroll = false
  el('toggle-autoscroll')?.setAttribute('aria-pressed', 'false')
  drawRunPicker()
  redrawConsole()
  try {
    const raw = await invoke<string[]>('read_run', { name })
    if (logSource !== name) return
    historyLines = raw.slice(-MAX_HISTORY_LINES).map(parseLog)
  } catch (error) {
    setNotice(error, true)
  } finally {
    if (logSource === name) historyLoading = false
  }
  if (logSource !== name) return
  redrawConsole()
  // a past run opens at its end: that is where it says how it went
  const out = el('log-console')
  if (out) out.scrollTop = out.scrollHeight
}

/** scrolls to the next (or previous) error; when the lines shown have no error, to warnings */
function jumpError(dir: 1 | -1): void {
  const out = el('log-console')
  if (!out) return
  let rows = [...out.querySelectorAll<HTMLElement>('.log-row[data-level="error"]')]
  if (!rows.length) rows = [...out.querySelectorAll<HTMLElement>('.log-row[data-level="warn"]')]
  if (!rows.length) {
    setNotice('no error or warning among the lines shown.')
    return
  }
  const top = out.scrollTop + 24
  const next =
    dir === 1
      ? (rows.find(r => r.offsetTop > top + 2) ?? rows[0])
      : ([...rows].reverse().find(r => r.offsetTop < top - 2) ?? rows[rows.length - 1])
  autoScroll = false
  el('toggle-autoscroll')?.setAttribute('aria-pressed', 'false')
  out.scrollTop = Math.max(0, next.offsetTop - 24)
  out.querySelector('.is-jumped')?.classList.remove('is-jumped')
  next.classList.add('is-jumped')
}

const LIVE_FPS_RX = /^(\d+(?:\.\d+)?) fps\b/

let logPolling = false
async function pollLog(): Promise<void> {
  if (logPolling) return
  logPolling = true
  try {
    const chunk = await invoke<LogChunk>('read_log', { offset: logOffset, stamp: logStamp })
    logExists = chunk.exists
    logOffset = chunk.exists ? chunk.offset : null
    logStamp = chunk.exists ? chunk.stamp : null
    const parsed = chunk.lines.map(parseLog)
    if (chunk.reset) logLines = []
    logLines.push(...parsed)
    if (logLines.length > MAX_LOG_LINES) logLines.splice(0, logLines.length - MAX_LOG_LINES)
    if (running()) {
      // the live readout (an idea of vodka's hero): the newest "N fps" line of the meter
      for (let i = parsed.length - 1; i >= 0; i--) {
        const m = parsed[i].target.endsWith('host::meter') ? LIVE_FPS_RX.exec(parsed[i].text) : null
        if (!m) continue
        liveFps = Number(m[1])
        for (const host of document.querySelectorAll<HTMLElement>('[data-last-run]')) host.innerHTML = lastRunHtml()
        updateChrome()
        break
      }
    }
    if ((chunk.reset || parsed.length) && logSource === 'live') {
      updateConsoleCounts()
      if (tab === 'console' && mode === 'advanced') appendConsole(chunk.reset ? logLines : parsed, chunk.reset)
    }
  } catch {
    // the next tick tries again
  } finally {
    logPolling = false
  }
}

function wireConsoleScroll(): void {
  const output = el('log-console')
  if (!output) return
  output.addEventListener('scroll', () => {
    const atBottom = output.scrollHeight - output.scrollTop - output.clientHeight < 36
    const jump = el('jump-latest')
    if (!atBottom && autoScroll) {
      autoScroll = false
      el('toggle-autoscroll')?.setAttribute('aria-pressed', 'false')
      if (jump) jump.hidden = logSource !== 'live'
    } else if (atBottom && jump) {
      jump.hidden = true
    }
  })
}

/* ============================================================================
 * settings page
 * ============================================================================ */

const UI_SCALE_CHOICES: [string, string][] = [
  ['auto', 'auto'],
  ['0.9', '90%'],
  ['1', '100%'],
  ['1.15', '115%'],
  ['1.3', '130%'],
]
let appliedZoom = 0

function readUiScale(): string {
  try {
    const v = localStorage.getItem(UI_SCALE_KEY)
    return v && UI_SCALE_CHOICES.some(([c]) => c === v) ? v : 'auto'
  } catch {
    return 'auto'
  }
}

function writeUiScale(value: string): void {
  try {
    localStorage.setItem(UI_SCALE_KEY, value)
  } catch {
    // storage unavailable: the choice lasts for this session
  }
}

async function autoUiZoom(): Promise<number> {
  try {
    const win = getCurrentWindow()
    const [size, factor] = await Promise.all([win.innerSize(), win.scaleFactor()])
    const fit = Math.min(size.width / factor / 1040, size.height / factor / 700)
    return Math.min(1.5, Math.max(0.85, Math.round(fit * 20) / 20))
  } catch {
    return 1
  }
}

async function applyUiScale(): Promise<void> {
  const pref = readUiScale()
  const zoom = pref === 'auto' ? await autoUiZoom() : Number(pref)
  if (!Number.isFinite(zoom) || Math.abs(zoom - appliedZoom) < 0.001) return
  appliedZoom = zoom
  try {
    await getCurrentWebview().setZoom(zoom)
  } catch {
    document.documentElement.style.zoom = String(zoom)
  }
}

function settingRow(label: string, desc: string, control: string, extraClass = ''): string {
  return `
    <div class="setting-row ${extraClass}">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">${label}</span></div>
        <p class="setting-desc">${desc}</p>
      </div>
      <div class="setting-control-cell">${control}</div>
    </div>`
}

const KEYS: [string, string][] = [
  ['controller', 'd-pad moves, a picks, b back, lb / rb pages, y plays'],
  ['ctrl + m', 'easy or advanced'],
  ['ctrl + 1 to 6', 'the pages'],
  ['ctrl + k', 'find a switch'],
  ['ctrl + f', 'search the log'],
  ['f8 / shift + f8', 'next or previous error in the log'],
  ['f5', 'read the daily script and the logs again'],
  ['esc', 'clear a search, close a drawer'],
]

interface CacheInfo {
  path: string
  exists: boolean
  files: number
  bytes: number
}
let cacheInfo: CacheInfo | undefined
let cacheLoading = false

function bytesText(n: number): string {
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(1)} gb`
  if (n >= 1024 ** 2) return `${Math.round(n / 1024 ** 2)} mb`
  return `${Math.round(n / 1024)} kb`
}

function cacheText(): string {
  if (cacheLoading) return 'counting the files...'
  if (!cacheInfo) return 'not measured yet.'
  if (!cacheInfo.path) return 'the daily script names no cache folder.'
  if (!cacheInfo.exists) return `${cacheInfo.path} is not there yet. the first start makes it.`
  return `${cacheInfo.path} · ${cacheInfo.files.toLocaleString()} files · ${bytesText(cacheInfo.bytes)}. read only here.`
}

function gpuText(): string {
  const gpu = runs.map(r => r.summary.gpu).find(Boolean)
  return gpu ? `${gpu} (from the latest log)` : runsLoaded ? 'not in the logs yet. it shows after the first start.' : 'reading the logs...'
}

interface PcCheck {
  id: string
  title: string
  tone: 'ok' | 'warn' | 'bad' | 'info'
  detail: string
  fix: string | null
  admin: boolean
  reboot: boolean
}
let pcChecks: PcCheck[] | undefined
let pcLoading = false
let pcFixing = ''

const TONE_WORD: Record<PcCheck['tone'], string> = { ok: 'fine', warn: 'worth fixing', bad: 'fix this', info: 'optional' }

const TONE_DOT: Record<PcCheck['tone'], string> = { ok: 'ok', warn: 'warn', bad: 'danger', info: 'hollow' }

/** the checks worth fixing: the count of the rail badge and of the status line */
function pcTodo(): PcCheck[] {
  return pcChecks?.filter(c => c.tone === 'warn' || c.tone === 'bad') ?? []
}

/** what "apply all" runs: the fixes worth making that need no restart of windows */
function pcApplyList(): PcCheck[] {
  return pcTodo().filter(c => c.fix && !c.reboot && !(c.id === 'nvprofile' && running()))
}

function pcChecksHtml(): string {
  if (pcLoading && !pcChecks) return `<p class="setting-desc cw-pc-wait">checking this pc...</p>`
  if (!pcChecks) return `<p class="setting-desc cw-pc-wait">not checked yet.</p>`
  return pcChecks
    .map(c => {
      // every check says where it stands; a note with nothing to do says "note"
      const word = c.tone === 'info' && !c.fix ? 'note' : TONE_WORD[c.tone]
      const badge = ` <span class="cw-fact is-${c.tone === 'bad' ? 'danger' : c.tone}">${word}</span>`
      const chips = c.fix
        ? `${c.admin ? '<span class="cw-chip" title="windows asks for administrator rights">administrator</span>' : ''}${
            c.reboot ? '<span class="cw-chip" title="needs a restart of windows">restart</span>' : ''
          }`
        : ''
      const btn = c.fix
        ? `<button type="button" class="btn sm${c.tone === 'info' ? '' : ' primary'}" data-pc-fix="${esc(c.id)}"${pcFixing || (c.id === 'nvprofile' && running()) ? ' disabled' : ''}>${pcFixing === c.id ? 'working...' : esc(c.fix)}</button>`
        : ''
      return settingRow(`<span class="dot ${TONE_DOT[c.tone]}"></span>${esc(c.title)}${badge}${chips}`, esc(c.detail), btn, 'cw-pc-row')
    })
    .join('')
}

/** the head of the pc setup page: a status badge with the count, apply all, check again */
function pcHeadHtml(): string {
  const todo = pcTodo().length
  const total = pcChecks?.length ?? 0
  const list = pcApplyList()
  const later = pcTodo().length - list.length
  const badge = !pcChecks
    ? `<span class="cw-badge"><span class="dot hollow"></span>${pcLoading ? 'checking this pc...' : 'not checked yet'}</span>`
    : todo
      ? `<span class="cw-badge is-warn"><span class="dot warn"></span>${plural(todo, 'thing')} worth fixing</span>`
      : `<span class="cw-badge is-ok"><span class="dot ok"></span>all fine</span>`
  // the same words and numbers as the rows below
  const count = (word: string) => pcChecks?.filter(c => (c.tone === 'info' && !c.fix ? 'note' : TONE_WORD[c.tone]) === word).length ?? 0
  const sub = !pcChecks
    ? ''
    : ['fine', 'worth fixing', 'fix this', 'optional', 'note']
        .map(w => [count(w), w] as const)
        .filter(([n]) => n)
        .map(([n, w]) => `${n} ${w}`)
        .join(' · ') + ` · ${plural(total, 'check')}`
  const runs = list.length
    ? `apply all runs: ${list.map(c => c.title).join(', ')}.${later ? ` ${later} more ${later === 1 ? 'needs' : 'need'} a restart or a closed game: use ${later === 1 ? 'its' : 'their'} own button.` : ''}`
    : todo
      ? `nothing for apply all: ${later === 1 ? 'the fix needs' : 'the fixes need'} a restart or a closed game. use ${later === 1 ? 'its' : 'their'} own button.`
      : ''
  const applyTip = list.length
    ? `runs, one after another:\n${list.map(c => `${c.title}: ${c.fix}${c.admin ? ' (administrator)' : ''}`).join('\n')}`
    : 'nothing to run'
  return `
    <div class="cw-setup-status">${badge}<span class="cw-setup-sub">${esc(sub)}</span>${runs ? `<span class="cw-setup-runs">${esc(runs)}</span>` : ''}</div>
    <div class="cw-setup-actions">
      <button type="button" class="btn sm ghost" data-action="pc-recheck" title="check again"${pcLoading || pcFixing ? ' disabled' : ''}>${icons.refresh}<span>check again</span></button>
      <button type="button" class="btn sm primary" id="pc-apply-all" data-action="pc-apply-all" title="${esc(applyTip)}"${list.length && !pcFixing && !pcLoading ? '' : ' disabled'}>${icons.shield}<span>${
        pcFixing && pcApplyingAll ? 'working...' : list.length ? `apply all (${list.length})` : 'apply all'
      }</span></button>
    </div>`
}

function drawPcChecks(): void {
  const host = el('pc-setup')
  if (host) host.innerHTML = pcChecksHtml()
  const head = el('pc-head')
  if (head) {
    // the head is redrawn: a button waiting for its second click there is gone
    if (armed && head.contains(armed.button)) disarmAll()
    head.innerHTML = pcHeadHtml()
  }
  drawFacts()
  updateChrome()
}

let pcApplyingAll = false

/** every fix of pcApplyList, one after another, through the same pc_fix call as the row buttons */
async function pcApplyAll(): Promise<void> {
  const list = pcApplyList()
  if (pcFixing || !list.length) return
  const done: string[] = []
  const failed: string[] = []
  pcApplyingAll = true
  try {
    for (const c of list) {
      pcFixing = c.id
      drawPcChecks()
      try {
        done.push(await invoke<string>('pc_fix', { id: c.id }))
      } catch (error) {
        failed.push(`${c.title}: ${friendly(error)}`)
      }
    }
  } finally {
    pcFixing = ''
    pcApplyingAll = false
  }
  if (failed.length) setNotice(`${done.length ? `${done.length} fixed. ` : ''}not fixed: ${failed.join(' · ')}`, true)
  else setNotice(done.join(' '))
  await loadPcChecks(true)
}

/* crash help: an exit code in, what it means and what to try out. the list of codes and their
 * meanings follows ignition's CrashHelp.cs (zro-zro-zro-zro/Ignition, MIT); the fixes are general advice. */
const CRASH_CODES: { codes: number[]; what: string; fix: string }[] = [
  { codes: [0x887a0005, 0x887a0006, 0x887a0007], what: 'the graphics card stopped responding (a gpu reset).', fix: 'raise the nvidia shader heap above, go back to daily, or lower the frame cap.' },
  { codes: [0xc0000005], what: 'access violation: the game or a driver read memory it may not.', fix: 'go back to daily. if it keeps happening, roll back the exe in settings.' },
  { codes: [0xc0000409], what: 'the game stopped itself (a safety check or an abort).', fix: 'go back to daily and keep the log if you report it.' },
  { codes: [0x80000003], what: 'an assertion in the game.', fix: 'go back to daily. the log has the line.' },
  { codes: [0xc000001d], what: 'the processor lacks an instruction the game layer needs.', fix: 'it needs a cpu with avx2.' },
  { codes: [0xc0000135, 0xc0000142], what: 'a dll is missing or failed to start.', fix: 'roll back the exe, or install the latest visual c++ redistributable (x64) and restart windows.' },
  { codes: [0xc0000017, 0x8007000e, 0xc000012d], what: 'out of memory.', fix: 'keep the pagefile system managed, close browsers, or play as a series s.' },
  { codes: [0xc00000fd, 0xc0000374], what: 'stack overflow or heap damage inside the game.', fix: 'go back to daily. some experiments cause it.' },
  { codes: [0xe06d7363], what: 'an unhandled c++ error, usually in the graphics driver.', fix: 'update the graphics driver, then let the shader cache rebuild once.' },
  { codes: [0xffffffff, 0x40010004, 0xc000013a], what: 'the game was ended from outside (task manager or its console closed).', fix: 'not a crash. close it with close game next time, so its shaders are kept.' },
  { codes: [0x887a0001, 0x887a0004, 0x80070057], what: 'direct3d refused a call.', fix: 'update the graphics driver and go back to daily.' },
]

/** seconds played over the kept runs, or null while there is nothing to show */
function playSeconds(): number | null {
  if (!runsLoaded) return null
  const kept = runs.filter(r => r.summary.started)
  return kept.length ? kept.reduce((a, r) => a + r.summary.seconds, 0) : null
}

function drawPlayTime(): void {
  const host = el('home-playtime')
  const num = el('home-playtime-num')
  if (!host || !num) return
  const sec = playSeconds()
  host.hidden = sec === null
  if (sec === null) return
  num.textContent = duration(sec)
  host.title = playTimeText()
}

function playTimeText(): string {
  if (!runsLoaded) return 'reading the logs...'
  const kept = runs.filter(r => r.summary.started)
  if (!kept.length) return 'no sessions in the kept logs yet.'
  const total = kept.reduce((a, r) => a + r.summary.seconds, 0)
  return `${duration(total)} over the ${plural(kept.length, 'session')} in the kept logs.`
}

function crashLookup(text: string): string {
  const t = text.trim()
  if (!t) return 'type the code the game closed with, like 0xC0000005 or -1073741819.'
  let code: number | undefined
  const hex = /0x([0-9a-f]{1,8})/i.exec(t)
  if (hex) code = parseInt(hex[1], 16)
  else if (/^-?\d+$/.test(t)) code = Number(t) >>> 0
  if (code === undefined || Number.isNaN(code)) return 'that is not a code. it looks like 0x887A0005 or -1073741819.'
  const e = CRASH_CODES.find(c => c.codes.includes(code!))
  const shown = `0x${code.toString(16).toUpperCase().padStart(8, '0')}`
  return e ? `${shown}: ${e.what} try: ${e.fix}` : `${shown} is not a known crash code. the log usually says more.`
}

function renderSetup(): string {
  if (!snap) return ''
  return `
    <div class="settings-shell">
      <div class="cw-setup-head" id="pc-head">${pcHeadHtml()}</div>
      <div class="flat-rows" id="pc-setup">${pcChecksHtml()}</div>
      <div class="adv-section">
        <h3 class="adv-section-title">crash help</h3>
        <div class="flat-rows">
          ${settingRow(
            'what does this code mean',
            `<span id="crash-answer">${esc(crashLookup(''))}</span>`,
            `<input type="text" class="cw-crash-input" id="crash-code" placeholder="0xC0000005" spellcheck="false" autocomplete="off" aria-label="crash code" />`,
          )}
        </div>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">this pc</h3>
        <div class="flat-rows">
          ${settingRow('graphics card', `<span id="pc-gpu">${esc(gpuText())}</span>`, '')}
          ${settingRow('play time', `<span>${esc(playTimeText())}</span>`, '')}
          ${settingRow(
            'shader cache',
            `<span id="pc-cache">${esc(cacheText())}</span>`,
            `<button type="button" class="btn sm ghost" data-action="measure-cache" title="count the files again">${icons.refresh}<span>measure</span></button>
             <button type="button" class="btn sm" data-open="cache">${icons.folder}<span>open</span></button>`,
          )}
        </div>
      </div>
    </div>`
}

async function loadPcChecks(force = false): Promise<void> {
  if (pcLoading || (pcChecks && !force)) return
  pcLoading = true
  drawPcChecks()
  try {
    pcChecks = await invoke<PcCheck[]>('pc_checks')
  } catch (error) {
    pcChecks = [{ id: 'err', title: 'this pc', tone: 'info', detail: `could not check: ${friendly(error)}. try check again.`, fix: null, admin: false, reboot: false }]
  } finally {
    pcLoading = false
  }
  drawPcChecks()
}

async function pcFix(id: string): Promise<void> {
  if (pcFixing) return
  pcFixing = id
  drawPcChecks()
  try {
    setNotice(await invoke<string>('pc_fix', { id }))
  } catch (error) {
    setNotice(`not fixed: ${error}`, true)
  } finally {
    pcFixing = ''
  }
  await loadPcChecks(true)
}

interface SavesInfo {
  path: string
  count: number
  bytes: number
  newest?: string | null
  list?: string[]
  slots?: SaveSlot[][]
  current?: SaveSlot[]
}

interface SaveSlot {
  slot: string
  mission: string
  percent: number
  autosave: boolean
}

/** mission pictures (fetched once, then cached by the backend), keyed by mission name */
const thumbs = new Map<string, string | null>()

function thumbHtml(slots: SaveSlot[] | undefined): string {
  const m = slots?.find(sl => thumbs.get(sl.mission))?.mission
  const url = m ? thumbs.get(m) : null
  return url ? `<img class="cw-save-thumb" src="${url}" alt="" />` : ''
}

async function loadThumbs(): Promise<void> {
  const all = [...(savesInfo?.current ?? []), ...(savesInfo?.slots ?? []).flat()]
  const todo = [...new Set(all.map(sl => sl.mission))].filter(m => !thumbs.has(m))
  if (!todo.length) return
  for (const m of todo) {
    try {
      thumbs.set(m, (await invoke<string | null>('save_thumb', { mission: m })) ?? null)
    } catch {
      thumbs.set(m, null)
    }
  }
  const list = el('save-list')
  if (list) list.innerHTML = saveListHtml()
}

/** "car service, 28% · autosave: car service, 28%" */
function slotsText(slots: SaveSlot[] | undefined): string {
  if (!slots?.length) return 'no story save read'
  return slots.map(sl => `${sl.autosave ? 'autosave: ' : ''}${sl.mission.toLowerCase()}, ${sl.percent}%`).join(' · ')
}
let savesInfo: SavesInfo | undefined

function backupWhen(name: string): string {
  const m = /^(auto|manual|before-restore)-(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})/.exec(name)
  if (!m) return name
  return `${m[3]}-${m[4]} ${m[5]}:${m[6]}${m[1] === 'auto' ? ' (before a start)' : m[1] === 'before-restore' ? ' (before a put back)' : ''}`
}

function savesText(): string {
  if (!savesInfo) return 'play\\data is copied to backups before every start. reading...'
  if (!savesInfo.count) return 'play\\data is copied to backups before every start. no copy yet.'
  return `copied before every start. ${plural(savesInfo.count, 'copy', 'copies')}, ${bytesText(savesInfo.bytes)}. newest ${backupWhen(savesInfo.newest ?? '')}. nothing is ever put back by itself.`
}

async function loadSaves(): Promise<void> {
  try {
    savesInfo = await invoke<SavesInfo>('saves_info')
  } catch {
    savesInfo = undefined
  }
  const host = el('pc-saves')
  if (host) host.textContent = savesText()
  const list = el('save-list')
  if (list) list.innerHTML = saveListHtml()
  void loadThumbs()
}

/** the newest backups, each with "put back": two clicks, refused while the game runs.
 * putting one back first moves the saves there now into the backups (before-restore-*). */
function saveListHtml(): string {
  const list = savesInfo?.list ?? []
  const now = settingRow('your saves now', esc(slotsText(savesInfo?.current)), thumbHtml(savesInfo?.current))
  if (!list.length) return now
  return now + list
    .map(
      (n, i) =>
        settingRow(
          `${esc(backupWhen(n))}${i === 0 ? ' <span class="cw-fact is-ok">newest</span>' : ''}`,
          `${esc(slotsText(savesInfo?.slots?.[i]))} <code class="cw-ro">${esc(n)}</code>`,
          `${thumbHtml(savesInfo?.slots?.[i])}<button type="button" class="btn sm" data-restore="${esc(n)}"${running() ? ' disabled' : ''} title="your saves now are kept as a backup first">${icons.revert}<span>put back</span></button>`,
        ),
    )
    .join('')
}

async function loadCache(force = false): Promise<void> {
  if (cacheLoading || (cacheInfo && !force)) return
  cacheLoading = true
  const show = () => {
    const host = el('pc-cache')
    if (host) host.textContent = cacheText()
  }
  show()
  try {
    cacheInfo = await invoke<CacheInfo>('cache_info')
  } catch {
    cacheInfo = undefined
  } finally {
    cacheLoading = false
  }
  show()
}

/* ============================================================================
 * background picture: the user's own, kept in local storage. nothing ships with causeway.
 * it is drawn into a canvas, so the page needs no data: image source
 * ============================================================================ */

let bgData = readBg()
let bgScrim = readBgScrim()

function readBg(): string {
  try {
    return localStorage.getItem(BG_KEY) ?? ''
  } catch {
    return ''
  }
}

function readBgScrim(): number {
  try {
    const n = Number(localStorage.getItem(BG_SCRIM_KEY))
    return n >= 40 && n <= 95 ? n : 78
  } catch {
    return 78
  }
}

function applyBgScrim(): void {
  const frame = el('app-frame')
  if (!frame) return
  frame.style.setProperty('--cw-scrim-top', `${Math.max(bgScrim - 24, 20)}%`)
  frame.style.setProperty('--cw-scrim', `${bgScrim}%`)
  frame.style.setProperty('--cw-scrim-end', `${Math.min(bgScrim + 10, 97)}%`)
}

function dataUrlBlob(url: string): Blob {
  const bin = atob(url.slice(url.indexOf(',') + 1))
  const bytes = new Uint8Array(bin.length)
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i)
  return new Blob([bytes], { type: 'image/jpeg' })
}

async function drawBg(): Promise<void> {
  const frame = el('app-frame')
  const cv = el<HTMLCanvasElement>('cw-bg')
  if (!frame || !cv) return
  applyBgScrim()
  if (bgData) {
    try {
      const bmp = await createImageBitmap(dataUrlBlob(bgData))
      cv.width = bmp.width
      cv.height = bmp.height
      cv.getContext('2d')?.drawImage(bmp, 0, 0)
      bmp.close()
      frame.classList.add('has-bg')
      return
    } catch {
      // a broken stored picture: show none
    }
  }
  frame.classList.remove('has-bg')
  cv.width = 0
  cv.height = 0
}

async function pickBg(file: File): Promise<void> {
  let bmp: ImageBitmap
  try {
    if (!file.type.startsWith('image/')) throw new Error('not a picture')
    bmp = await createImageBitmap(file)
  } catch {
    setNotice('could not read that file as a picture.', true)
    return
  }
  const scale = Math.min(1, 1920 / bmp.width)
  const c = document.createElement('canvas')
  c.width = Math.max(1, Math.round(bmp.width * scale))
  c.height = Math.max(1, Math.round(bmp.height * scale))
  c.getContext('2d')?.drawImage(bmp, 0, 0, c.width, c.height)
  bmp.close()
  const url = c.toDataURL('image/jpeg', 0.82)
  try {
    localStorage.setItem(BG_KEY, url)
  } catch {
    setNotice('that picture is too big to keep. try a smaller one.', true)
    return
  }
  bgData = url
  await drawBg()
  if (tab === 'settings') redrawPreservingFocus()
  setNotice('background picture set. it stays on this pc.')
}

function removeBg(): void {
  try {
    localStorage.removeItem(BG_KEY)
  } catch {
    // nothing kept
  }
  bgData = ''
  void drawBg()
  if (tab === 'settings') redrawPreservingFocus()
}

/* ============================================================================
 * the menu next to the big play button
 * ============================================================================ */

function playMenuHtml(): string {
  const lock = running() || !snap || !!snap.error || starting || closing
  const item = (action: string, icon: string, label: string, off: boolean) =>
    `<button type="button" class="cw-menu-item" role="menuitem" tabindex="-1" data-action="${action}"${off ? ' disabled' : ''}>${icon}<span>${label}</span></button>`
  return [
    item('menu-series', icons.chip, snap?.seriesS ? 'play as series x' : 'play as series s', lock),
    item('menu-intro', icons.play, snap?.intro ? 'play without the intro' : 'play with the intro', lock),
    '<div class="cw-menu-sep" role="separator"></div>',
    item('menu-backup', icons.copy, 'back up saves now', lock),
    item('menu-log', icons.console, 'open the log', false),
  ].join('')
}

function menuItems(): HTMLButtonElement[] {
  return [...document.querySelectorAll<HTMLButtonElement>('#play-menu .cw-menu-item:not(:disabled)')]
}

function setPlayMenu(open: boolean, focusBack = false): void {
  const menu = el('play-menu')
  const btn = el<HTMLButtonElement>('play-more')
  if (!menu || !btn) return
  menuOpen = open
  btn.setAttribute('aria-expanded', String(open))
  menu.hidden = !open
  if (!open) {
    if (focusBack) btn.focus()
    return
  }
  menuSig = playMenuHtml()
  menu.innerHTML = menuSig
  const r = btn.getBoundingClientRect()
  menu.style.top = `${Math.round(r.bottom + 6)}px`
  menu.style.right = `${Math.max(8, Math.round(document.documentElement.clientWidth - r.right))}px`
  menuItems()[0]?.focus()
}

/** keeps an open menu true to the game's state (it locks when the game starts) */
function syncPlayMenu(): void {
  if (!menuOpen) return
  if (tab !== 'play') {
    setPlayMenu(false)
    return
  }
  const menu = el('play-menu')
  const html = playMenuHtml()
  if (!menu || html === menuSig) return
  const at = document.activeElement instanceof HTMLElement && menu.contains(document.activeElement) ? document.activeElement.dataset.action : ''
  menuSig = html
  menu.innerHTML = html
  if (at) (menu.querySelector<HTMLButtonElement>(`[data-action="${at}"]:not(:disabled)`) ?? menuItems()[0])?.focus()
}

function renderSettings(): string {
  if (!snap) return ''
  const active = detectActivePreset(theme)
  const custom = hasCustomTokenOverrides(theme)
  const preset = getPreset(active)
  const resolved = resolveEffectiveTokens(theme)
  const chips = PALETTE_PRESETS.map(p => {
    const pressed = p.id === active && !custom
    return `<button type="button" class="theme-chip" data-preset="${p.id}" aria-pressed="${pressed}" title="${esc(p.tagline)}">
      <span class="theme-chip-dots" aria-hidden="true">
        <span style="background:${p.tokens.bg}"></span>
        <span style="background:${p.tokens.surface}"></span>
        <span style="background:${p.tokens.accent}"></span>
      </span>
      <span>${esc(p.name)}</span>
    </button>`
  }).join('')
  const scale = readUiScale()
  const scaleCtl = `<div class="segmented" role="radiogroup" aria-label="interface size">${UI_SCALE_CHOICES.map(
    ([v, l]) => `<button type="button" class="seg-btn" data-ui-scale="${v}" aria-pressed="${v === scale}">${l}</button>`,
  ).join('')}</div>`

  // dated rows, newest first (the order the backend gives). the date is read from the file's
  // own first line, the only place the snapshot has one
  const rollbacks = snap.rollbacks.length
    ? snap.rollbacks
        .map((r, i) => {
          const when = /\b\d\d-\d\d(?: \d\d:\d\d)?/.exec(r.tip)?.[0] ?? ''
          return `
          <div class="cw-rb-row${i === 0 ? ' is-newest' : ''}">
            <span class="cw-rb-name">${esc(r.name.toLowerCase())}</span>
            <span class="cw-rb-date">${esc(when || 'no date')}</span>
            ${i === 0 ? '<span class="cw-chip" title="the newest backup, not the build installed now">newest backup</span>' : '<span></span>'}
            <span class="cw-rb-tip" title="${esc(r.tip)}">${esc(r.tip.toLowerCase())}</span>
            <button type="button" class="btn sm" data-rollback="${esc(r.path)}" title="${esc(r.tip)}"${running() ? ' disabled' : ''}>${icons.revert}<span>roll back</span></button>
          </div>`
        })
        .join('')
    : ''

  const rollbackSection = snap.rollbacks.length
    ? `
      <div class="adv-section cw-first">
        <h3 class="adv-section-title">installed build and backups</h3>
        <div class="flat-rows">
          <div class="setting-row cw-rollback">
            <div class="setting-info">
              <div class="setting-label-row"><span class="setting-label">installed now <b class="cw-accent">${esc(snap.build)}</b></span></div>
              <p class="setting-desc">${running() ? 'close the game first.' : `the rows below are backups of earlier builds, not the one installed now. roll back puts one in place of ${exeName()}, in its own console window. only the exe changes. saves stay. click twice to confirm.`}</p>
            </div>
            <div class="cw-rollbacks">${rollbacks}</div>
          </div>
        </div>
      </div>`
    : ''

  const p = snap.paths
  const pathRow = (label: string, path: string, which?: string) =>
    settingRow(
      label,
      `<code>${esc(path)}</code>`,
      which ? `<button type="button" class="btn sm" data-open="${which}">${icons.folder}<span>open</span></button>` : '',
    )

  return `
    <div class="settings-shell">
      ${rollbackSection}
      <div class="adv-section${rollbackSection ? '' : ' cw-first'}">
        <h3 class="adv-section-title">saves</h3>
        <div class="flat-rows">
          ${settingRow(
            'save backups',
            `<span id="pc-saves">${esc(savesText())}</span>`,
            `<button type="button" class="btn sm" data-action="backup-saves">${icons.copy}<span>back up now</span></button>
             <button type="button" class="btn sm" data-open="backups">${icons.folder}<span>open</span></button>`,
          )}
          <div id="save-list">${saveListHtml()}</div>
        </div>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">look</h3>
        <div class="flat-rows">
          ${settingRow(
            'mode',
            'easy: the play page and a short menu. advanced: every switch, profiles and the console. ctrl + m.',
            `<div class="segmented" role="radiogroup" aria-label="mode">
              <button type="button" class="seg-btn" data-mode="easy" aria-pressed="${mode === 'easy'}">easy</button>
              <button type="button" class="seg-btn" data-mode="advanced" aria-pressed="${mode === 'advanced'}">advanced</button>
            </div>`,
          )}
          ${settingRow('theme', 'six palettes. default: ember.', `<div class="theme-presets-inline">${chips}</div>`, 'cw-row-wrap')}
          ${settingRow(
            'palette studio',
            'fine tune each colour of the theme.',
            `<button type="button" class="palette-trigger" id="palette-trigger" data-action="open-palette" aria-haspopup="dialog" aria-expanded="${paletteOpen}" aria-controls="palette-drawer">
              <span class="swatch-trio" id="palette-trigger-swatches" aria-hidden="true">
                ${[resolved.bg, resolved.surface, resolved.accent].map(c => `<span class="swatch-dot" style="background:${c}"></span>`).join('')}
              </span>
              <span id="palette-trigger-name">${esc(custom ? `${preset.name} (custom)` : preset.name)}</span>
            </button>`,
          )}
          ${settingRow('interface size', 'auto grows the launcher with its window.', scaleCtl)}
          ${settingRow(
            'background picture',
            bgData ? 'your own picture sits behind the pages. kept on this pc only.' : 'pick your own picture to sit behind the pages. kept on this pc only.',
            `<input type="file" id="bg-file" accept="image/*" hidden>
             <button type="button" class="btn sm" data-action="pick-bg">${icons.image}<span>pick a picture</span></button>
             <button type="button" class="btn sm ghost" data-action="remove-bg"${bgData ? '' : ' disabled'}>remove</button>`,
          )}
          ${settingRow(
            'picture dimming',
            bgData ? 'how dark the layer over the picture is.' : 'pick a picture first.',
            `<input type="range" class="cw-bg-range" id="bg-scrim" min="40" max="95" step="1" value="${bgScrim}" aria-label="picture dimming"${bgData ? '' : ' disabled'}>
             <span class="cw-ro" id="bg-scrim-out">${bgScrim}%</span>`,
          )}
        </div>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">folders</h3>
        <div class="flat-rows">
          ${pathRow('play folder', p.play, 'play')}
          ${pathRow('log', p.log, 'logs')}
          ${pathRow('daily script', p.src)}
          ${pathRow('run copy', `${p.run}, written at each start`)}
          ${pathRow('choices', p.state)}
        </div>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">keys</h3>
        <div class="cw-keys">
          ${KEYS.map(([k, what]) => `<div class="cw-key"><kbd>${k}</kbd><span>${what}</span></div>`).join('')}
        </div>
      </div>
      <div class="adv-section">
        <h3 class="adv-section-title">about</h3>
        <div class="flat-rows">
          ${settingRow(
            `causeway <span class="cw-ro">v${esc(snap.version)}</span>`,
            'based on vodka launcher (gpl-3.0). a modified version of the vodka launcher by skuza and contributors, gpl-3.0-or-later: its shell, themes and palette studio are theirs. ideas from oceandrive, thanos larp and the larp bat launchers. see LICENSE and CREDITS.md in the source folder. causeway makes no network calls.',
            '',
          )}
        </div>
      </div>
    </div>`
}

/* ============================================================================
 * palette studio (vodka's slide-over drawer)
 * ============================================================================ */

function setPaletteOpen(next: boolean): void {
  paletteOpen = next
  const drawer = el('palette-drawer')
  el('drawer-backdrop')?.classList.toggle('open', next)
  if (drawer) {
    drawer.classList.toggle('open', next)
    drawer.setAttribute('aria-hidden', String(!next))
  }
  el('palette-trigger')?.setAttribute('aria-expanded', String(next))
  if (next) {
    drawPaletteDrawer()
    window.setTimeout(() => drawer?.querySelector<HTMLElement>('button, input')?.focus(), 50)
  } else {
    el('palette-trigger')?.focus()
  }
}

function drawPaletteDrawer(): void {
  const body = el('palette-drawer-body')
  if (!body) return
  const activePreset = detectActivePreset(theme)
  const custom = hasCustomTokenOverrides(theme)
  const resolved = resolveEffectiveTokens(theme)
  const presetsHtml = PALETTE_PRESETS.map(p => `
      <button type="button" class="preset-card" data-preset="${p.id}" aria-pressed="${p.id === activePreset && !custom}">
        <span class="preset-card-left">
          <span class="preset-chip" aria-hidden="true">
            <span style="background:${p.tokens.bg}"></span>
            <span style="background:${p.tokens.surface}"></span>
            <span style="background:${p.tokens.accent}"></span>
          </span>
          <span>
            <span class="preset-name">${esc(p.name)}</span><br>
            <span class="preset-tagline">${esc(p.tagline)}</span>
          </span>
        </span>
        <span class="preset-check">${icons.check}</span>
      </button>`).join('')
  const coreHtml = CORE_TOKEN_KEYS.map(key => {
    const meta = THEME_TOKENS.find(t => t.key === key)!
    const val = resolved[key]
    return `
      <div class="swatch-field">
        <span class="swatch-field-label">${esc(meta.label)}</span>
        <div class="swatch-input-row">
          <input type="color" class="swatch-picker" data-swatch-picker="${key}" value="${val}" aria-label="${esc(meta.label)}">
          <input type="text" class="swatch-hex" data-swatch-hex="${key}" value="${val}" maxlength="7" spellcheck="false" aria-label="${esc(meta.label)} hex">
        </div>
      </div>`
  }).join('')
  const allHtml = THEME_TOKENS.map(meta => {
    const val = resolved[meta.key]
    return `
      <div class="token-row">
        <span class="token-row-label" title="--${meta.key}">${esc(meta.label)}</span>
        <input type="color" class="swatch-picker" data-swatch-picker="${meta.key}" value="${val}" aria-label="${esc(meta.label)}">
        <input type="text" class="swatch-hex" data-swatch-hex="${meta.key}" value="${val}" maxlength="7" spellcheck="false" aria-label="${esc(meta.label)} hex">
      </div>`
  }).join('')
  body.innerHTML = `
    <div>
      <div class="drawer-section-label">presets</div>
      <div class="preset-list">${presetsHtml}</div>
    </div>
    <div>
      <div class="drawer-section-label">quick swatches</div>
      <div class="swatch-grid">${coreHtml}</div>
    </div>
    <details class="tokens-disclosure" id="palette-tokens-disclosure"${tokensOpen ? ' open' : ''}>
      <summary><span>all 14 tokens</span><span class="chevron">${icons.chevron}</span></summary>
      <div class="token-list">${allHtml}</div>
    </details>`
  updatePaletteReset()
}

function updatePaletteReset(): void {
  const btn = el<HTMLButtonElement>('palette-reset-btn')
  if (!btn) return
  const custom = hasCustomTokenOverrides(theme)
  btn.textContent = custom ? 'reset overrides' : 'reset to ember'
  btn.disabled = !custom && detectActivePreset(theme) === 'ember'
}

function applyTokenColorChange(tokenKey: string, hexValue: string, fromCoreAccent = false): void {
  const normalized = normalizeHex(hexValue)
  if (!isValidHex(normalized)) return
  if (detectActivePreset(theme) === 'ink') theme.colors = { ...getPreset('ink').tokens, ...theme.colors }
  theme.colors[tokenKey] = normalized
  if (fromCoreAccent && tokenKey === 'accent') {
    const ink = contrastInkForHex(normalized)
    theme.colors['accent-fg'] = ink
    for (const input of document.querySelectorAll<HTMLInputElement>('[data-swatch-picker="accent-fg"], [data-swatch-hex="accent-fg"]')) {
      input.value = ink
    }
  }
  for (const input of document.querySelectorAll<HTMLInputElement>(
    `[data-swatch-picker="${CSS.escape(tokenKey)}"], [data-swatch-hex="${CSS.escape(tokenKey)}"]`,
  )) {
    if (document.activeElement !== input) input.value = normalized
    input.removeAttribute('aria-invalid')
  }
  applyThemeToDocument(theme)
  updatePaletteTrigger()
  const active = detectActivePreset(theme)
  const custom = hasCustomTokenOverrides(theme)
  for (const btn of document.querySelectorAll<HTMLButtonElement>('.preset-card[data-preset]')) {
    btn.setAttribute('aria-pressed', String(btn.dataset.preset === active && !custom))
  }
  updatePaletteReset()
  scheduleColorSave()
}

function setPreset(id: PresetId): void {
  theme = buildThemeForPreset(id)
  applyThemeToDocument(theme)
  saveTheme()
  drawPaletteDrawer()
  updatePaletteTrigger()
}

/* ============================================================================
 * pages
 * ============================================================================ */

/** first run: no play folder found, so ask for its root */
function renderFirstRun(): string {
  return `
    <div class="play-stack cw-home">
      <section class="cw-daily" aria-label="first run">
        <div class="cw-daily-copy">
          <span class="cw-daily-text">where is your play folder?</span>
          <span class="cw-changes-list">type or paste the folder that holds <code>play\\bin\\launch.ps1</code>, for example <code>D:\\Games\\Causeway</code>.</span>
        </div>
      </section>
      <div class="cw-setup-row">
        <input type="text" id="root-input" class="input cw-mono cw-wide" spellcheck="false" autocomplete="off" placeholder="D:\\Games\\Causeway" value="${esc(rootDraft)}" />
        <button type="button" class="btn sm" data-action="save-root">${icons.folder}<span>use this folder</span></button>
      </div>
      <p class="setting-desc">causeway keeps this in %APPDATA%\\Causeway\\root.txt and restarts. you can also set the CAUSEWAY_ROOT variable, or put causeway.exe in a launcher folder inside it.</p>
    </div>`
}

let rootDraft = ''

function renderPane(): void {
  const canvas = el('canvas')
  const pane = el('pane')
  if (!canvas || !pane) return
  if (snap?.needsSetup) {
    pane.setAttribute('aria-labelledby', 'tab-play')
    pane.innerHTML = renderFirstRun()
    return
  }
  canvas.classList.toggle('is-console', tab === 'console')
  // the page is drawn anew: nothing on it waits for a second click any more
  disarmAll()
  pane.setAttribute('aria-labelledby', 'tab-' + tab)
  switch (tab) {
    case 'play':
      pane.innerHTML = renderPlay()
      break
    case 'switches':
      pane.innerHTML = renderSwitches()
      break
    case 'profiles':
      pane.innerHTML = renderProfiles()
      void loadDiff()
      break
    case 'console':
      pane.innerHTML = renderConsole()
      appendConsole(shownLines(), true)
      wireConsoleScroll()
      break
    case 'setup':
      pane.innerHTML = renderSetup()
      void loadCache()
      void loadPcChecks()
      break
    case 'settings':
      pane.innerHTML = renderSettings()
      void loadSaves()
      break
  }
  updateChrome()
}

let enterTimer: number | undefined
/** lets the page come in once (see #pane.is-entering in causeway.css) */
function playEnter(): void {
  const pane = el('pane')
  if (!pane) return
  pane.classList.remove('is-entering')
  void pane.offsetWidth
  pane.classList.add('is-entering')
  window.clearTimeout(enterTimer)
  enterTimer = window.setTimeout(() => pane.classList.remove('is-entering'), 800)
}

function setMode(next: Mode, remember = true): void {
  if (mode === next) return
  mode = next
  // easy has a short rail: a page it does not keep goes back to play
  if (next === 'easy' && !EASY_TABS.includes(tab)) tab = 'play'
  if (remember) {
    try {
      localStorage.setItem(MODE_KEY, next)
    } catch {
      // storage unavailable: the choice lasts for this session
    }
  }
  if (notice && !notice.error) setNotice()
  renderPane()
  playEnter()
  const canvas = el('canvas')
  if (canvas) canvas.scrollTop = 0
}

/** redraws the page after a change, keeping the scroll position and the focused control */
function redrawPreservingFocus(): void {
  if (mode === 'advanced' && tab === 'console') {
    updateChrome()
    drawRunPicker()
    return
  }
  const active = document.activeElement as HTMLElement | null
  if (active instanceof HTMLInputElement && active.type === 'text' && (active.dataset.value || active.dataset.featNum || active.dataset.featText || active.id === 'switch-search')) {
    // typing: leave the field alone, only the rest follows
    if (mode === 'advanced' && tab === 'switches') {
      const count = el('changed-count')
      if (count) count.textContent = String(overrides().length)
      // the search box sits outside the list: the rows can follow (a reset while it has focus)
      if (active.id === 'switch-search' && el('switch-list')) drawSwitchList()
    }
    updateChrome()
    return
  }
  let selector = ''
  if (active && active !== document.body) {
    if (active.id) selector = '#' + CSS.escape(active.id)
    else
      selector = Object.entries(active.dataset)
        .map(([k, v]) => `[data-${k.replace(/[A-Z]/g, c => '-' + c.toLowerCase())}="${CSS.escape(v ?? '')}"]`)
        .join('')
  }
  const canvas = el('canvas')
  const top = canvas?.scrollTop ?? 0
  if (mode === 'advanced' && tab === 'switches' && el('switch-list')) {
    drawSwitchList()
    updateChrome()
  } else {
    renderPane()
  }
  if (canvas) canvas.scrollTop = top
  if (selector) document.querySelector<HTMLElement>(selector)?.focus({ preventScroll: true })
}

function selectTab(next: Tab, focus = false): void {
  if (mode === 'easy' && !EASY_TABS.includes(next)) {
    tab = next
    // a shortcut or link from easy mode visits advanced; it does not become the saved mode
    setMode('advanced', false)
  } else if (tab !== next) {
    tab = next
    if (notice && !notice.error) setNotice()
    renderPane()
    playEnter()
    const canvas = el('canvas')
    if (canvas) canvas.scrollTop = 0
  }
  if (focus) el('tab-' + next)?.focus()
}

/* ============================================================================
 * events
 * ============================================================================ */

async function runAction(name: string, btn: HTMLButtonElement): Promise<void> {
  switch (name) {
    case 'save-root': {
      rootDraft = el<HTMLInputElement>('root-input')?.value ?? rootDraft
      try {
        // checks the folder, keeps it, and restarts the launcher on it
        await invoke('set_root', { path: rootDraft })
      } catch (error) {
        setNotice(error, true)
      }
      break
    }
    case 'dismiss-notice':
      setNotice()
      break
    case 'play':
      await launch()
      break
    case 'see-run':
      selectTab('console')
      break
    case 'home-more':
      homeMore = !homeMore
      saveFlag(HOME_MORE_KEY, homeMore)
      redrawPreservingFocus()
      break
    case 'older-builds':
      selectTab('settings')
      break
    case 'rail-status':
      selectTab(running() ? 'console' : 'play')
      break
    case 'reset-all':
      await apply('reset_all', {})
      break
    case 'back-to-daily':
      await apply('back_to_daily', {})
      if (!changeCount()) setNotice('back on the daily setup. nothing is changed now.')
      break
    case 'save-profile': {
      const name = (el<HTMLInputElement>('profile-name')?.value ?? profileDraft).trim()
      if (!name) {
        setNotice('give the profile a name first.')
        el('profile-name')?.focus()
        break
      }
      profileDraft = ''
      const input = el<HTMLInputElement>('profile-name')
      if (input) input.value = ''
      await apply('save_profile', { name })
      break
    }
    case 'copy-diff': {
      await navigator.clipboard.writeText(diffText())
      const prev = btn.innerHTML
      btn.innerHTML = `${icons.check}<span>copied</span>`
      window.setTimeout(() => (btn.innerHTML = prev), 1400)
      break
    }
    case 'toggle-grouped':
      grouped = !grouped
      saveFlag(GROUPED_KEY, grouped)
      btn.setAttribute('aria-pressed', String(grouped))
      drawSwitchList()
      break
    case 'clear-log-search': {
      logSearch = ''
      const inp = el<HTMLInputElement>('log-search')
      if (inp) {
        inp.value = ''
        inp.focus()
      }
      btn.hidden = true
      redrawConsole()
      break
    }
    case 'prev-error':
      jumpError(-1)
      break
    case 'next-error':
      jumpError(1)
      break
    case 'measure-cache':
      await loadCache(true)
      break
    case 'pc-recheck':
      await loadPcChecks(true)
      break
    case 'pc-apply-all':
      if (!pendingApplyAll) {
        // the first click arms the button, the second runs the fixes
        disarmAll()
        pendingApplyAll = true
        armed = { button: btn, html: btn.innerHTML }
        btn.classList.add('is-armed')
        btn.innerHTML = `${icons.shield}<span>sure? click again</span>`
        armTimer = window.setTimeout(disarmAll, 3500)
        break
      }
      disarmAll()
      await pcApplyAll()
      break
    case 'all-settings':
      selectTab('switches')
      break
    case 'backup-saves': {
      btn.disabled = true
      try {
        const name = await invoke<string>('backup_saves')
        setNotice(`saves copied to backups\\causeway-saves\\${name}`)
      } catch (error) {
        setNotice(`could not back up: ${error}`, true)
      } finally {
        btn.disabled = false
      }
      await loadSaves()
      break
    }
    case 'changed-only':
      changedOnly = !changedOnly
      btn.setAttribute('aria-pressed', String(changedOnly))
      drawSwitchList()
      break
    case 'clear-search': {
      switchSearch = ''
      const inp = el<HTMLInputElement>('switch-search')
      if (inp) {
        inp.value = ''
        inp.focus()
      }
      btn.hidden = true
      drawSwitchList()
      break
    }
    case 'open-palette':
      setPaletteOpen(!paletteOpen)
      break
    case 'close-palette':
      setPaletteOpen(false)
      break
    case 'palette-reset':
      setPreset(hasCustomTokenOverrides(theme) ? detectActivePreset(theme) : 'ember')
      break
    case 'palette-copy': {
      await navigator.clipboard.writeText(formatCssTokensSnippet(theme))
      const prev = btn.innerHTML
      btn.innerHTML = `${icons.check}<span>copied</span>`
      window.clearTimeout(copyFeedbackTimer)
      copyFeedbackTimer = window.setTimeout(() => (btn.innerHTML = prev), 1600)
      break
    }
    case 'win-min':
      await getCurrentWindow().minimize()
      break
    case 'win-max':
      await getCurrentWindow().toggleMaximize()
      await syncWindowMaxState()
      break
    case 'win-close':
      await getCurrentWindow().close()
      break
    case 'toggle-autoscroll':
      autoScroll = !autoScroll
      btn.setAttribute('aria-pressed', String(autoScroll))
      if (autoScroll) {
        const out = el('log-console')
        if (out) out.scrollTop = out.scrollHeight
        const jump = el('jump-latest')
        if (jump) jump.hidden = true
      }
      break
    case 'jump-latest': {
      autoScroll = true
      el('toggle-autoscroll')?.setAttribute('aria-pressed', 'true')
      const out = el('log-console')
      if (out) out.scrollTop = out.scrollHeight
      btn.hidden = true
      break
    }
    case 'copy-logs': {
      const visible = shownLines().filter(inFilter)
      if (!visible.length) break
      await navigator.clipboard.writeText(
        visible
          .map(l => `${l.time ? l.time + ' ' : ''}${l.level === 'out' ? '' : l.level + ' '}${l.target ? l.target + ': ' : ''}${l.text}\n`)
          .join(''),
      )
      const prev = btn.innerHTML
      btn.innerHTML = `${icons.check}<span>copied</span>`
      window.setTimeout(() => (btn.innerHTML = prev), 1400)
      break
    }
    case 'open-logs':
      await invoke('open_folder', { which: 'logs' })
      break
    case 'rail-collapse':
      railCollapsed = !railCollapsed
      saveFlag(RAIL_KEY, railCollapsed)
      updateChrome()
      break
    case 'pick-bg':
      el<HTMLInputElement>('bg-file')?.click()
      break
    case 'remove-bg':
      removeBg()
      break
    case 'play-menu':
      setPlayMenu(!menuOpen)
      break
    case 'menu-series':
    case 'menu-intro': {
      setPlayMenu(false)
      if (running() || !snap || snap.error || starting || closing) break
      // the same start option as its row on the home: flipped, kept, then play
      if (name === 'menu-series') {
        const want = !snap.seriesS
        await apply('set_start', { seriesS: want })
        if (snap?.seriesS !== want) break
      } else {
        const want = !snap.intro
        await apply('set_start', { intro: want })
        if (snap?.intro !== want) break
      }
      await launch()
      break
    }
    case 'menu-backup':
      setPlayMenu(false)
      if (!running()) await runAction('backup-saves', btn)
      break
    case 'menu-log':
      setPlayMenu(false)
      selectTab('console')
      break
    case 'open-play':
      await invoke('open_folder', { which: 'play' })
      break
  }
}

async function onSegment(key: string, val: string): Promise<void> {
  if (key === 'fps') {
    await apply('set_frame_rate', { fps: Number(val) })
  } else if (key === 'series') {
    await apply('set_start', { seriesS: val === 's' })
  } else if (key === 'prompts') {
    if (sw('LARP_PROMPTS')) await setSwitches([{ name: 'LARP_PROMPTS', on: true, val: `"${val}"` }])
  } else if (key === 'shaders') {
    // only a set the picker offers: a line of the script or a folder the backend found
    if (shaderOpts().some(o => o.val === val)) {
      await setSwitches([{ name: SHADER_SWITCH, on: true, val }])
    }
  } else if (key === 'input') {
    await setSwitches([{ name: 'LARP_KEYBOARD', on: val === 'kbm' }])
  } else if (key.startsWith('val:')) {
    const row = VALUE_ROWS.find(r => `val:${r.name}` === key)
    if (!row) return
    if (row.pills.some(([v]) => v === val)) await setSwitches([{ name: row.name, on: true, val: `"${val}"` }])
    else if (row.unset[0] === val) await setSwitches([{ name: row.name, on: false }])
  } else if (key === 'fg') {
    if (val === 'streamline') {
      const dir = variant('LARP_STREAMLINE_DIR', isStreamline)
      if (!dir) return
      await setSwitches([
        { name: 'LARP_FRAME_GENERATOR', on: true, val: '"streamline"' },
        { name: 'LARP_STREAMLINE_DIR', on: true, val: dir },
      ])
    } else {
      await setSwitches([
        { name: 'LARP_FRAME_GENERATOR', on: false },
        {
          name: 'LARP_STREAMLINE_DIR',
          on: true,
          val: variant('LARP_STREAMLINE_DIR', isNoStreamline) ?? "Join-Path $bin 'no-streamline'",
        },
      ])
    }
  }
}

async function onPack(which: string, on: boolean): Promise<void> {
  if (which === 'extras') {
    await setSwitches(EXTRAS.filter(n => sw(n)).map(name => ({ name, on })))
    return
  }
  const pack = variant('LARP_SHADER_REPLACE', isPack)
  if (!pack) return
  if (on) {
    await setSwitches([{ name: 'LARP_SHADER_REPLACE', on: true, val: pack }])
  } else {
    const other = sw('LARP_SHADER_REPLACE')?.lines.find(l => !isPack(l.val))
    await setSwitches([other ? { name: 'LARP_SHADER_REPLACE', on: true, val: other.val } : { name: 'LARP_SHADER_REPLACE', on: false }])
  }
}

let logSearchTimer: number | undefined

async function refreshAll(): Promise<void> {
  try {
    await reload()
  } catch (error) {
    setNotice(error, true)
  }
  redrawPreservingFocus()
  void loadRuns()
  if (mode === 'advanced' && tab === 'profiles') void loadDiff()
}

function wireEvents(): void {
  app.addEventListener('click', async event => {
    const target = event.target as HTMLElement
    if (target.id === 'drawer-backdrop') {
      setPaletteOpen(false)
      return
    }
    const button = target.closest<HTMLButtonElement>('button')
    if (!button || button.disabled) return
    const d = button.dataset
    try {
      if (d.uiScale) {
        writeUiScale(d.uiScale)
        for (const b of document.querySelectorAll<HTMLButtonElement>('[data-ui-scale]')) {
          b.setAttribute('aria-pressed', String(b.dataset.uiScale === d.uiScale))
        }
        await applyUiScale()
      } else if (d.tab) {
        selectTab(d.tab as Tab)
      } else if (d.mode) {
        setMode(d.mode as Mode)
      } else if (d.speed) {
        if (button.getAttribute('aria-pressed') !== 'true') await applySpeed(d.speed as SpeedId)
      } else if (d.pill) {
        await setSwitches([{ name: d.pill, on: button.getAttribute('aria-pressed') !== 'true' }])
      } else if (d.profileApply) {
        if (button.getAttribute('aria-pressed') !== 'true') await apply('apply_profile', { name: d.profileApply })
      } else if (d.profileSave) {
        await apply('save_profile', { name: d.profileSave })
      } else if (d.profileDelete) {
        if (pendingDelete === d.profileDelete) {
          pendingDelete = ''
          await apply('delete_profile', { name: d.profileDelete })
        } else {
          // the first click arms the button, the second deletes; one armed button at a time
          disarmAll()
          pendingDelete = d.profileDelete
          armed = { button, html: button.innerHTML }
          button.classList.add('is-armed')
          button.innerHTML = '<span>delete?</span>'
          armTimer = window.setTimeout(disarmAll, 3500)
        }
      } else if (d.profileIdea) {
        profileDraft = d.profileIdea
        const input = el<HTMLInputElement>('profile-name')
        if (input) {
          input.value = profileDraft
          input.focus()
        }
      } else if (d.group) {
        if (closedGroups.has(d.group)) closedGroups.delete(d.group)
        else closedGroups.add(d.group)
        drawSwitchList()
      } else if (d.action) {
        await runAction(d.action, button)
      } else if (d.featPick && d.val !== undefined) {
        if (button.getAttribute('aria-pressed') !== 'true') await setFeature(d.featPick, { pick: Number(d.val) })
      } else if (d.seg && d.val !== undefined) {
        if (button.getAttribute('aria-pressed') !== 'true') await onSegment(d.seg, d.val)
      } else if (d.reset) {
        await apply('reset_switch', { name: d.reset })
      } else if (d.restore) {
        if (pendingRestore !== d.restore) {
          disarmAll()
          pendingRestore = d.restore
          armed = { button, html: button.innerHTML }
          button.classList.add('is-armed')
          button.innerHTML = `${icons.revert}<span>sure? click again</span>`
          armTimer = window.setTimeout(disarmAll, 3500)
          return
        }
        const name = d.restore
        disarmAll()
        try {
          const kept = await invoke<string>('restore_saves', { name })
          setNotice(`saves put back from ${backupWhen(name)}. the ones you had are kept as ${kept}.`)
        } catch (error) {
          setNotice(`not put back: ${friendly(error)}`, true)
        }
        await loadSaves()
      } else if (d.rollback) {
        if (pendingRollback !== d.rollback) {
          disarmAll()
          pendingRollback = d.rollback
          armed = { button, html: button.innerHTML }
          button.classList.add('is-armed')
          button.innerHTML = `${icons.revert}<span>sure? click again</span>`
          armTimer = window.setTimeout(disarmAll, 3500)
          return
        }
        disarmAll()
        await invoke('rollback', { path: d.rollback })
        setNotice('rollback started in its own window. the build name follows when it is done.')
      } else if (d.open) {
        await invoke('open_folder', { which: d.open })
      } else if (d.pcFix) {
        await pcFix(d.pcFix)
      } else if (d.logFilter) {
        logFilter = d.logFilter as LogFilter
        for (const b of document.querySelectorAll<HTMLButtonElement>('[data-log-filter]')) {
          b.setAttribute('aria-pressed', String(b.dataset.logFilter === logFilter))
        }
        appendConsole(shownLines(), true)
      } else if (d.preset) {
        setPreset(d.preset as PresetId)
      }
    } catch (error) {
      setNotice(error, true)
    }
  })

  // the play menu closes on a click anywhere else, and when the window changes size
  document.addEventListener(
    'pointerdown',
    event => {
      if (menuOpen && !(event.target instanceof Element && event.target.closest('#play-menu, #play-more'))) setPlayMenu(false)
    },
    true,
  )
  window.addEventListener('resize', () => {
    if (menuOpen) setPlayMenu(false)
  })

  app.addEventListener('change', event => {
    const t = event.target as HTMLInputElement | HTMLSelectElement
    const d = t.dataset
    const checked = (t as HTMLInputElement).checked
    if (t.id === 'bg-file') {
      const file = (t as HTMLInputElement).files?.[0]
      t.value = ''
      if (file) void pickBg(file)
    } else if (t.id === 'bg-scrim') {
      try {
        localStorage.setItem(BG_SCRIM_KEY, String(bgScrim))
      } catch {
        // the choice lasts for this session
      }
    } else if (t.id === 'run-pick') {
      void selectRun(t.value)
    } else if (d.easy === 'weather') {
      void setSwitches(['LARP_WEATHER_FIX', 'LARP_RAIN_FIX'].filter(n => sw(n)).map(name => ({ name, on: checked })))
    } else if (d.feat) {
      void setFeature(d.feat, { checked })
    } else if (d.featSelect) {
      void setFeature(d.featSelect, { pick: Number(t.value) })
    } else if (d.featNum || d.featText) {
      void setFeature((d.featNum ?? d.featText)!, { text: t.value })
    } else if (d.shaderPick) {
      void onSegment('shaders', t.value)
    } else if (d.quick || d.sw) {
      void setSwitches([{ name: (d.quick ?? d.sw)!, on: checked }])
    } else if (d.pack) {
      void onPack(d.pack, checked)
    } else if (d.start) {
      void apply('set_start', d.start === 'seriesS' ? { seriesS: checked } : { intro: checked })
    } else if (d.variant) {
      void setSwitches([{ name: d.variant, on: true, val: t.value }])
    } else if (d.value) {
      const v = quote(t.value)
      void setSwitches([{ name: d.value, on: true, val: v }]).then(() => drawSwitchList())
    } else if (d.swatchHex && !isValidHex(t.value)) {
      t.value = resolveEffectiveTokens(theme)[d.swatchHex]
      t.removeAttribute('aria-invalid')
    }
  })

  app.addEventListener('keydown', event => {
    const t = event.target as HTMLInputElement
    if (event.key === 'Enter' && t.type === 'text' && (t.dataset?.value || t.dataset?.featNum || t.dataset?.featText)) t.blur()
    if (event.key === 'Enter' && t.id === 'root-input') {
      const save = document.querySelector<HTMLButtonElement>('[data-action="save-root"]')
      if (save) void runAction('save-root', save)
    }
    if (event.key === 'Enter' && t.id === 'profile-name') {
      const save = document.querySelector<HTMLButtonElement>('[data-action="save-profile"]')
      if (save) void runAction('save-profile', save)
    }
  })

  app.addEventListener('input', event => {
    const t = event.target as HTMLInputElement
    if (t.id === 'switch-search') {
      switchSearch = t.value
      const clear = document.querySelector<HTMLButtonElement>('.search-clear')
      if (clear) clear.hidden = !switchSearch
      drawSwitchList()
    } else if (t.id === 'log-search') {
      logSearch = t.value
      const clear = document.querySelector<HTMLButtonElement>('[data-action="clear-log-search"]')
      if (clear) clear.hidden = !logSearch
      window.clearTimeout(logSearchTimer)
      logSearchTimer = window.setTimeout(redrawConsole, 140)
    } else if (t.id === 'bg-scrim') {
      bgScrim = Number(t.value)
      applyBgScrim()
      const out = el('bg-scrim-out')
      if (out) out.textContent = `${bgScrim}%`
    } else if (t.id === 'crash-code') {
      const out = el('crash-answer')
      if (out) out.textContent = crashLookup(t.value)
    } else if (t.id === 'profile-name') {
      profileDraft = t.value
    } else if (t.type === 'range' && t.dataset.featNum) {
      // the readout follows the slider; the choice is stored when it is let go
      const out = document.querySelector<HTMLElement>(`[data-out="${CSS.escape(t.dataset.featNum)}"]`)
      if (out) out.textContent = `${t.value} ${out.dataset.unit ?? ''}`
    } else if (t.dataset.swatchPicker) {
      const key = t.dataset.swatchPicker
      applyTokenColorChange(key, t.value, (CORE_TOKEN_KEYS as readonly string[]).includes(key))
    } else if (t.dataset.swatchHex) {
      const key = t.dataset.swatchHex
      if (isValidHex(t.value)) applyTokenColorChange(key, t.value, (CORE_TOKEN_KEYS as readonly string[]).includes(key))
      else t.setAttribute('aria-invalid', 'true')
    }
  })

  app.addEventListener(
    'toggle',
    event => {
      const t = event.target as HTMLElement
      if (t.id === 'palette-tokens-disclosure') tokensOpen = (t as HTMLDetailsElement).open
    },
    true,
  )

  document.addEventListener(
    'keydown',
    event => {
      if (menuOpen) {
        if (event.key === 'Escape') {
          event.preventDefault()
          event.stopPropagation()
          setPlayMenu(false, true)
          return
        }
        if (event.key === 'Tab') {
          setPlayMenu(false)
        } else if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) {
          event.preventDefault()
          const items = menuItems()
          const i = items.indexOf(document.activeElement as HTMLButtonElement)
          const down = event.key === 'ArrowDown'
          const n = event.key === 'Home' ? 0
            : event.key === 'End' ? items.length - 1
            : i < 0 ? (down ? 0 : items.length - 1)
            : (i + (down ? 1 : -1) + items.length) % items.length
          items[n]?.focus()
          return
        }
      } else if (event.key === 'ArrowDown' && (event.target as HTMLElement).id === 'play-more') {
        event.preventDefault()
        setPlayMenu(true)
        return
      }
      if (event.key === 'Escape' && paletteOpen) {
        event.preventDefault()
        setPaletteOpen(false)
        return
      }
      const ctrl = event.ctrlKey || event.metaKey
      const key = event.key.toLowerCase()
      if (event.key === 'Escape') {
        const t = event.target as HTMLInputElement
        if (t.id === 'switch-search' && switchSearch) {
          document.querySelector<HTMLButtonElement>('[data-action="clear-search"]')?.click()
          event.preventDefault()
        } else if (t.id === 'log-search' && logSearch) {
          document.querySelector<HTMLButtonElement>('[data-action="clear-log-search"]')?.click()
          event.preventDefault()
        }
        return
      }
      if (ctrl && key === 'k') {
        event.preventDefault()
        if (mode !== 'advanced' || tab !== 'switches') selectTab('switches')
        el<HTMLInputElement>('switch-search')?.focus()
        return
      }
      if (ctrl && key === 'f') {
        event.preventDefault()
        if (mode !== 'advanced' || tab !== 'console') selectTab('console')
        el<HTMLInputElement>('log-search')?.focus()
        return
      }
      if (ctrl && key === 'm') {
        event.preventDefault()
        setMode(mode === 'easy' ? 'advanced' : 'easy')
        return
      }
      if (ctrl && /^[1-6]$/.test(event.key)) {
        event.preventDefault()
        selectTab(TABS[Number(event.key) - 1].id)
        return
      }
      if (event.key === 'F5') {
        event.preventDefault()
        void refreshAll()
        return
      }
      if (event.key === 'F8' && mode === 'advanced' && tab === 'console') {
        event.preventDefault()
        jumpError(event.shiftKey ? -1 : 1)
        return
      }
      if (!(event.target instanceof HTMLElement) || !event.target.closest('.rail-nav[role="tablist"]')) return
      const ids = TABS.map(t => t.id)
      const i = ids.indexOf(tab)
      switch (event.key) {
        case 'ArrowUp':
        case 'ArrowLeft':
          selectTab(ids[(i + ids.length - 1) % ids.length], true)
          break
        case 'ArrowDown':
        case 'ArrowRight':
          selectTab(ids[(i + 1) % ids.length], true)
          break
        case 'Home':
          selectTab(ids[0], true)
          break
        case 'End':
          selectTab(ids[ids.length - 1], true)
          break
        default:
          return
      }
      event.preventDefault()
    },
    true,
  )

  window.addEventListener('focus', () => {
    void reload()
      .then(() => redrawPreservingFocus())
      .catch(error => setNotice(error, true))
    void loadRuns()
  })
  window.setInterval(() => void pollStatus(), 2000)
  window.setInterval(() => {
    const t = el('live-time')
    if (t) t.textContent = liveTimeText()
  }, 15000)
  startGamepad()
  window.setInterval(() => void pollLog(), 1000)
}

/* ============================================================================
 * shell
 * ============================================================================ */

async function syncWindowMaxState(): Promise<void> {
  try {
    const maximized = await getCurrentWindow().isMaximized()
    el('app-frame')?.classList.toggle('is-maximized', maximized)
    const btn = el<HTMLButtonElement>('win-max-btn')
    if (btn) {
      btn.innerHTML = maximized ? icons.winRestore : icons.winMax
      btn.setAttribute('aria-label', maximized ? 'restore window' : 'maximize window')
      btn.title = maximized ? 'restore' : 'maximize'
    }
  } catch {
    // outside a tauri window
  }
}

/** the quiet folder list under the pages: [open_folder which, label, tooltip, icon] */
const SHORTCUTS: [string, string, string, string][] = [
  ['backups', 'saves backups', 'open the folder with the save copies', icons.copy],
  ['logs', 'logs', 'open play\\logs', icons.console],
  ['play', 'play folder', 'open the play folder', icons.folder],
  ['cache', 'shader cache', 'open the shader cache folder', icons.stack],
]

function mountShell(): void {
  app.innerHTML = `
    <div class="app-frame mode-${mode}${railCollapsed ? ' rail-collapsed' : ''}" id="app-frame">
      <div class="titlebar" data-tauri-drag-region>
        <div class="win-controls" aria-label="window controls">
          <button type="button" class="win-btn" data-action="win-min" title="minimize" aria-label="minimize window">${icons.winMin}</button>
          <button type="button" class="win-btn" id="win-max-btn" data-action="win-max" title="maximize" aria-label="maximize window">${icons.winMax}</button>
          <button type="button" class="win-btn close" data-action="win-close" title="close" aria-label="close window">${icons.winClose}</button>
        </div>
      </div>

      <div class="shell">
        <canvas class="cw-bg" id="cw-bg" aria-hidden="true"></canvas>
        <aside class="rail" aria-label="navigation">
          <div class="wordmark" data-tauri-drag-region aria-label="causeway">
            <span class="wordmark-name" data-tauri-drag-region>causeway</span>
            <span class="wordmark-by" data-tauri-drag-region>gta vi</span>
          </div>
          <nav class="rail-nav" role="tablist" aria-orientation="vertical" aria-label="pages">
            ${TABS.map(
              t => `
              <button type="button" class="nav-item" id="tab-${t.id}" role="tab" data-tab="${t.id}" aria-controls="pane" aria-selected="${t.id === tab}"${mode === 'easy' && t.id !== tab && !EASY_TABS.includes(t.id) ? ' hidden' : ''}>
                ${t.icon}
                <span class="nav-label">${t.label}</span>
                <span class="nav-meta">
                  ${t.id === 'switches' ? '<span class="nav-pill" id="nav-badge-switches" title="changed from daily" hidden>0</span>' : ''}
                  ${t.id === 'setup' ? '<span class="nav-pill" id="nav-badge-setup" hidden>0</span>' : ''}
                  ${t.id === 'console' ? '<span class="dot live" id="nav-dot-console" hidden></span>' : ''}
                </span>
              </button>`,
            ).join('')}
          </nav>
          <div class="cw-shortcuts" role="group" aria-label="shortcuts">
            <span class="cw-shortcuts-title">shortcuts</span>
            ${SHORTCUTS.map(
              ([which, label, tip, icon]) =>
                `<button type="button" class="cw-shortcut" data-open="${which}" title="${tip}" aria-label="${label}">${icon}<span>${label}</span></button>`,
            ).join('')}
          </div>
          <div class="rail-footer">
            <div class="segmented cw-mode" role="radiogroup" aria-label="mode" title="easy: a short menu and plain words. advanced: every switch and tool. ctrl + m">
              <button type="button" class="seg-btn" data-mode="easy" aria-pressed="${mode === 'easy'}">easy</button>
              <button type="button" class="seg-btn" data-mode="advanced" aria-pressed="${mode === 'advanced'}">advanced</button>
            </div>
            <button type="button" class="rail-update-btn cw-about" data-tab="settings" title="about causeway, in settings">
              <span class="rail-update-ver" id="rail-ver">causeway</span>
              <span class="rail-update-label">about</span>
            </button>
            <button type="button" class="cw-shortcut cw-collapse" id="rail-collapse" data-action="rail-collapse" aria-pressed="${railCollapsed}">${icons.collapse}<span>collapse</span></button>
          </div>
        </aside>

        <div class="workspace">
          <main class="canvas" id="canvas">
            <div class="canvas-inner">
              <header class="page-head">
                <div class="page-head-copy">
                  <h1 class="page-title" id="topbar-title">play</h1>
                  <p class="page-meta" id="topbar-meta"></p>
                </div>
                <div class="cw-playtime" id="home-playtime" hidden>
                  <span class="cw-playtime-label">play time</span>
                  <span class="cw-playtime-num" id="home-playtime-num"></span>
                </div>
                <div class="cw-play-group">
                  <button type="button" class="btn btn-launch cw-hero-play" data-action="play" data-icon="play">${icons.play}<span>play</span></button>
                  <button type="button" class="cw-play-more" id="play-more" data-action="play-menu" aria-haspopup="menu" aria-expanded="false" aria-controls="play-menu" aria-label="more ways to play" title="more ways to play">${icons.kebab}</button>
                </div>
              </header>
              <div class="notice" id="notice" role="status" hidden></div>
              <div id="pane" role="tabpanel"></div>
            </div>
          </main>
        </div>
      </div>

      <footer class="actionbar">
        <button type="button" class="foot-status" data-action="rail-status" title="show the log">
          <span class="dot" id="rail-status-dot"></span>
          <span class="rail-status-text" id="rail-status-text" aria-live="polite">starting...</span>
        </button>
        <button type="button" class="btn text" data-action="open-logs" title="open play\\logs">${icons.folder}<span>logs</span></button>
        <button type="button" class="btn text" data-action="backup-saves" title="copies play\\data to backups now. it also happens before every start">${icons.copy}<span>back up saves</span></button>
        <button type="button" class="btn primary btn-launch" data-action="play" data-icon="play">${icons.play}<span>play</span></button>
      </footer>
    </div>

    <div class="cw-menu" id="play-menu" role="menu" aria-label="more ways to play" hidden></div>

    <div class="drawer-backdrop" id="drawer-backdrop"></div>
    <aside class="palette-drawer" id="palette-drawer" role="dialog" aria-label="palette studio" aria-hidden="true">
      <div class="drawer-head">
        <span class="drawer-head-title">${icons.palette}<span>palette studio</span></span>
        <button type="button" class="btn sm icon-only ghost" data-action="close-palette" aria-label="close">${icons.close}</button>
      </div>
      <div class="drawer-body" id="palette-drawer-body"></div>
      <div class="drawer-foot">
        <button type="button" class="btn sm" id="palette-reset-btn" data-action="palette-reset">reset</button>
        <button type="button" class="btn sm primary" data-action="palette-copy">${icons.copy}<span>copy css tokens</span></button>
      </div>
    </aside>`
}

let startRun = ''

async function main(): Promise<void> {
  applyThemeToDocument(theme)
  // `causeway.exe --mode=advanced --tab=console` opens there once; the remembered mode is not changed
  try {
    const start = await invoke<Startup>('startup')
    if (start.mode === 'easy' || start.mode === 'advanced') mode = start.mode
    if (start.tab && TABS.some(t => t.id === start.tab)) {
      tab = start.tab as Tab
      if (!EASY_TABS.includes(tab)) mode = 'advanced'
    }
    if (start.run) startRun = start.run
  } catch {
    // outside a tauri window
  }
  mountShell()
  void drawBg()
  wireEvents()
  void syncWindowMaxState()
  void applyUiScale()
  window.addEventListener('resize', () => {
    void syncWindowMaxState()
    void applyUiScale()
  })
  try {
    await reload()
  } catch (error) {
    setNotice(error, true)
  }
  renderPane()
  playEnter()
  void pollLog()
  void loadRuns()
  // the pc checks feed the rail badge and the status line; they only read
  window.setTimeout(() => void loadPcChecks(), 1200)
  if (startRun) void selectRun(startRun)
}

void main()
