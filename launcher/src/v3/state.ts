// Causeway 3.0.0 V3 — central reactive store & action dispatchers

import type { Op } from '../features'
import type { Snapshot } from '../types'
import { ipc } from './ipc'
import type { AppState, DiagnosticsSub, GraphicsSub, ModsSub, NavId } from './types'
import { parseLogLine, toast } from './utils'

const COLLAPSE_KEY = 'causeway.v3.railCollapsed'
const SCALE_KEY = 'causeway.v3.uiScale'

const listeners = new Set<() => void>()
let reqSeq = 0

export const state: AppState = {
  nav: 'play',
  graphicsSub: 'display',
  modsSub: 'addons',
  diagnosticsSub: 'sessions',
  railCollapsed: safeGet(COLLAPSE_KEY) === '1',
  uiScale: clampScale(Number(safeGet(SCALE_KEY) || '100')),

  snap: null,
  error: null,
  running: false,
  preparing: false,

  hw: null,
  screen: null,
  pad: null,
  runs: [],
  lastRecap: null,
  history: [],
  checks: null,
  gpuApps: [],
  cache: null,
  saves: null,
  vise: null,
  addons: [],
  update: null,
  f10Rows: null,
  f10Output: null,

  logLines: [],
  logOffset: 0,
  logStamp: '',
  logFilter: 'all',
  logQuery: '',

  switchQuery: '',
  switchGroup: 'all',
  switchChangedOnly: false,
  switchShowDev: false,
  switchHighlight: null,

  presetPreview: null,
  dismissedBanner: null,

  prep: {
    running: false,
    phase: '',
    done: 0,
    total: 0,
    eta: '',
    summary: '',
  },
}

function safeGet(k: string): string | null {
  try { return localStorage.getItem(k) } catch { return null }
}

function safeSet(k: string, v: string): void {
  try { localStorage.setItem(k, v) } catch {}
}

function clampScale(n: number): number {
  return [90, 100, 110, 120].includes(n) ? n : 100
}

export function subscribe(fn: () => void): () => void {
  listeners.add(fn)
  return () => listeners.delete(fn)
}

export function notify(): void {
  for (const fn of listeners) fn()
}

export function applyUiScale(pct: number): void {
  const s = clampScale(pct)
  state.uiScale = s
  safeSet(SCALE_KEY, String(s))
  ;(document.documentElement.style as unknown as { zoom: string }).zoom = s === 100 ? '' : `${s}%`
  notify()
}

export function toggleRail(): void {
  state.railCollapsed = !state.railCollapsed
  safeSet(COLLAPSE_KEY, state.railCollapsed ? '1' : '0')
  notify()
}

export function navigate(nav: NavId, sub?: string): void {
  state.nav = nav
  if (nav === 'graphics' && sub && ['display', 'ingame', 'switches'].includes(sub)) {
    state.graphicsSub = sub as GraphicsSub
  }
  if (nav === 'mods' && sub && ['addons', 'multiplayer', 'profiles'].includes(sub)) {
    state.modsSub = sub as ModsSub
  }
  if (nav === 'diagnostics' && sub && ['sessions', 'console', 'setup'].includes(sub)) {
    state.diagnosticsSub = sub as DiagnosticsSub
  }
  // Lazily load view-specific data in the background
  if (nav === 'graphics' && state.graphicsSub === 'ingame' && !state.f10Rows) {
    void loadF10Rows()
  }
  if (nav === 'mods') {
    void loadModsData()
  }
  if (nav === 'diagnostics') {
    if (state.diagnosticsSub === 'console') void pollLog(false)
    if (state.diagnosticsSub === 'setup') void loadSetupData()
    if (state.diagnosticsSub === 'sessions') void loadSessionData()
  }
  notify()
}

export function jumpToSwitch(name: string): void {
  state.nav = 'graphics'
  state.graphicsSub = 'switches'
  state.switchQuery = name
  state.switchShowDev = true
  state.switchChangedOnly = false
  state.switchGroup = 'all'
  state.switchHighlight = name
  notify()
  window.setTimeout(() => {
    const row = document.querySelector(`[data-switch-name="${CSS.escape(name)}"]`)
    row?.scrollIntoView({ block: 'center', behavior: 'smooth' })
  }, 60)
  window.setTimeout(() => {
    if (state.switchHighlight === name) {
      state.switchHighlight = null
      notify()
    }
  }, 2400)
}

export function applySnapshot(s: Snapshot): void {
  state.snap = s
  state.running = s.running
  state.error = s.error
  notify()
}

export async function refreshSnapshot(): Promise<void> {
  try {
    const s = await ipc.load()
    applySnapshot(s)
  } catch (e) {
    state.error = String(e)
    notify()
  }
}

export async function applyOps(ops: Op[], successMsg?: string): Promise<boolean> {
  if (!state.snap || !ops.length) return false
  try {
    const next = await ipc.setSwitches(ops, state.snap.reviewKey)
    applySnapshot(next)
    if (successMsg) toast(successMsg, 'ok')
    return true
  } catch (e) {
    toast(`Could not save: ${String(e)}`, 'bad')
    return false
  }
}

export async function resetSwitch(name: string): Promise<void> {
  if (!state.snap) return
  try {
    const next = await ipc.resetSwitch(name, state.snap.reviewKey)
    applySnapshot(next)
    toast(`Reset ${name}`, 'ok')
  } catch (e) {
    toast(`Reset failed: ${String(e)}`, 'bad')
  }
}

export async function setFrameRate(fps: number): Promise<void> {
  if (!state.snap) return
  try {
    const next = await ipc.setFrameRate(fps, state.snap.reviewKey)
    applySnapshot(next)
  } catch (e) {
    toast(`Frame cap failed: ${String(e)}`, 'bad')
  }
}

export async function setConsole(seriesS: boolean): Promise<void> {
  if (!state.snap) return
  try {
    const next = await ipc.setStart(seriesS, undefined, state.snap.reviewKey)
    applySnapshot(next)
  } catch (e) {
    toast(`Console mode failed: ${String(e)}`, 'bad')
  }
}

export async function previewPreset(id: string): Promise<void> {
  if (!state.snap) return
  try {
    state.presetPreview = await ipc.hardwarePresetPreview(
      id,
      state.snap.reviewKey,
      state.snap.frameRate,
      state.snap.iniShadows.stamp,
    )
    notify()
  } catch (e) {
    toast(`Preset preview failed: ${String(e)}`, 'bad')
  }
}

export async function applyPreset(id: string): Promise<void> {
  const p = state.presetPreview
  if (!state.snap) return
  try {
    const iniStamp = p?.iniStamp ?? state.snap.iniShadows.stamp
    const next = await ipc.applyHardwarePreset(id, state.snap.reviewKey, state.snap.frameRate, iniStamp)
    state.presetPreview = null
    applySnapshot(next)
    toast('Graphics preset applied', 'ok')
  } catch (e) {
    toast(`Preset failed: ${String(e)}`, 'bad')
  }
}

export async function restorePreset(): Promise<void> {
  if (!state.snap) return
  try {
    const next = await ipc.restoreHardwarePreset(
      state.snap.reviewKey,
      state.snap.frameRate,
      state.snap.iniShadows.stamp,
    )
    applySnapshot(next)
    toast('Previous settings restored', 'ok')
  } catch (e) {
    toast(`Restore failed: ${String(e)}`, 'bad')
  }
}

export async function loadBootProbes(): Promise<void> {
  // Fire all lightweight probes concurrently without blocking first paint
  const tasks: Promise<unknown>[] = [
    ipc.autosetDetect().then(hw => { if (hw) { state.hw = hw; notify() } }).catch(() => {}),
    ipc.primaryScreen().then(sc => { if (sc) { state.screen = sc; notify() } }).catch(() => {}),
    ipc.padStatus().then(pad => { state.pad = pad ?? null; notify() }).catch(() => {}),
    ipc.runs().then(runs => { if (Array.isArray(runs)) { state.runs = runs; notify() } }).catch(() => {}),
    ipc.pcChecks().then(checks => { if (Array.isArray(checks)) { state.checks = checks; notify() } }).catch(() => {}),
    ipc.lastSession(++reqSeq).then(r => { if (r) { state.lastRecap = r; notify() } }).catch(() => {}),
    ipc.cacheInfo().then(c => { if (c) { state.cache = c; notify() } }).catch(() => {}),
  ]
  await Promise.allSettled(tasks)
}

export async function loadSessionData(): Promise<void> {
  try {
    const [last, hist, apps] = await Promise.all([
      ipc.lastSession(++reqSeq).catch(() => null),
      ipc.sessionHistory(++reqSeq).catch(() => null),
      ipc.gpuApps().catch(() => []),
    ])
    if (last) state.lastRecap = last
    if (hist?.sessions) state.history = hist.sessions
    if (Array.isArray(apps)) state.gpuApps = apps
    notify()
  } catch {}
}

export async function loadSetupData(): Promise<void> {
  try {
    const [checks, apps, cache] = await Promise.all([
      ipc.pcChecks().catch(() => null),
      ipc.gpuApps().catch(() => []),
      ipc.cacheInfo().catch(() => null),
    ])
    if (Array.isArray(checks)) state.checks = checks
    if (Array.isArray(apps)) state.gpuApps = apps
    if (cache) state.cache = cache
    notify()
  } catch {}
}

export async function loadModsData(): Promise<void> {
  try {
    const [addons, vise, saves] = await Promise.all([
      ipc.addonsList().catch(() => []),
      ipc.viseMods().catch(() => null),
      ipc.savesInfo().catch(() => null),
    ])
    if (Array.isArray(addons)) state.addons = addons
    if (vise) state.vise = vise
    if (saves) state.saves = saves
    notify()
  } catch {}
}

export async function loadF10Rows(): Promise<void> {
  if (!state.snap) return
  try {
    const rows = await ipc.f10Rows(
      state.snap.iniShadows.stamp,
      state.snap.reviewKey,
      state.snap.frameRate,
    )
    state.f10Rows = rows ?? []
    state.f10Output = {
      path: state.snap.iniShadows.path,
      stamp: state.snap.iniShadows.stamp,
      editable: state.snap.iniShadows.editable !== false,
    }
    notify()
  } catch {}
}

export async function pollLog(reset = false): Promise<void> {
  try {
    const chunk = await ipc.readLog(reset ? 0 : state.logOffset, reset ? '' : state.logStamp)
    let changed = false
    if (chunk.reset || reset) {
      if (state.logLines.length > 0 || reset) changed = true
      state.logLines = []
    }
    state.logOffset = chunk.offset
    state.logStamp = chunk.stamp
    if (chunk.lines?.length) {
      for (const raw of chunk.lines) {
        state.logLines.push(parseLogLine(raw))
      }
      if (state.logLines.length > 2000) {
        state.logLines = state.logLines.slice(-1500)
      }
      changed = true
    }
    if (changed) notify()
  } catch {}
}

export async function pollStatus(): Promise<void> {
  try {
    const [st, pad] = await Promise.all([
      ipc.status().catch(() => null),
      ipc.padStatus().catch(() => undefined),
    ])
    let changed = false
    if (st && (st.running !== state.running || Boolean(st.preparing) !== state.preparing)) {
      state.running = st.running
      state.preparing = Boolean(st.preparing)
      changed = true
    }
    if (pad !== undefined) {
      const nextPad = pad ?? null
      if (JSON.stringify(nextPad) !== JSON.stringify(state.pad ?? null)) {
        state.pad = nextPad
        changed = true
      }
    }
    if (changed) notify()
  } catch {}
}

export async function startGame(mode: 'normal' | 'safe' | 'solo' = 'normal'): Promise<void> {
  try {
    if (mode === 'safe') await ipc.launchSafe()
    else if (mode === 'solo') await ipc.launchSolo()
    else await ipc.launch()
    state.running = true
    toast(mode === 'safe' ? 'Launching in safe mode…' : 'Launching Causeway…', 'ok')
    notify()
  } catch (e) {
    toast(`Launch failed: ${String(e)}`, 'bad')
  }
}

export async function runPrecompile(usedOnly = false): Promise<void> {
  state.prep = { running: true, phase: 'list', done: 0, total: 0, eta: 'Working out time left', summary: '' }
  notify()
  try {
    await ipc.precompileRun(true, usedOnly, false)
    toast('Shader preparation started', 'ok')
  } catch (e) {
    state.prep.running = false
    toast(`Precompile failed: ${String(e)}`, 'bad')
    notify()
  }
}
