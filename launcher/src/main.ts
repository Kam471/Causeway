// Causeway 3.0.0 — Clean-Slate V3 Launcher Entrypoint
// Single tonal dark stylesheet (v3.css), frameless zero-flash startup, modular 5-view + Settings UI.

import './v3.css'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { isPaletteShortcut } from './command'
import { ipc } from './v3/ipc'
import { closePalette, isPaletteOpen, openPalette } from './v3/palette'
import { renderShell } from './v3/shell'
import {
  applySnapshot,
  applyUiScale,
  loadBootProbes,
  notify,
  pollLog,
  pollStatus,
  state,
  subscribe,
} from './v3/state'

const root = document.getElementById('app')!
let renderQueued = false

function scheduleRender(): void {
  if (renderQueued) return
  renderQueued = true
  window.requestAnimationFrame(() => {
    renderQueued = false
    renderShell(root)
  })
}

subscribe(scheduleRender)

document.addEventListener('keydown', e => {
  if (isPaletteShortcut(e)) {
    e.preventDefault()
    if (isPaletteOpen()) closePalette()
    else openPalette()
  }
})

async function revealWindow(): Promise<void> {
  try {
    await new Promise<void>(resolve =>
      window.requestAnimationFrame(() => window.requestAnimationFrame(() => resolve())),
    )
    const w = getCurrentWindow()
    await w.show()
    await w.setFocus()
  } catch {
    // Preview mode (browser without Tauri window) — ignore gracefully
  }
}

async function boot(): Promise<void> {
  // Apply persisted UI scale before first paint
  applyUiScale(state.uiScale)

  try {
    const [snap, start] = await Promise.all([
      ipc.load(),
      ipc.startup().catch(() => null),
    ])
    applySnapshot(snap)
    if (start?.tab === 'switches') state.nav = 'graphics'
    else if (start?.tab === 'console') { state.nav = 'diagnostics'; state.diagnosticsSub = 'console' }
    else if (start?.tab === 'setup') { state.nav = 'diagnostics'; state.diagnosticsSub = 'setup' }
    else if (start?.tab === 'settings') state.nav = 'settings'
  } catch (e) {
    state.error = String(e)
    notify()
  }

  // Paint immediately and reveal frameless window with zero white flash
  renderShell(root)
  void revealWindow()

  // Background non-blocking probes (hardware, screen, DualSense, sessions, PC checks)
  void loadBootProbes()

  // Live precompile progress events
  try {
    await listen<{
      phase?: string
      done?: number
      total?: number
      eta?: string
      summary?: string
      finished?: boolean
    }>('precompile', ev => {
      const p = ev.payload ?? {}
      state.prep = {
        running: !p.finished,
        phase: p.phase ?? state.prep.phase,
        done: p.done ?? state.prep.done,
        total: p.total ?? state.prep.total,
        eta: p.eta ?? state.prep.eta,
        summary: p.summary ?? state.prep.summary,
      }
      notify()
    })
  } catch {}

  // Lightweight 2.5s status + DualSense battery/link polling
  window.setInterval(() => {
    void pollStatus()
    if (state.nav === 'diagnostics' && state.diagnosticsSub === 'console') {
      void pollLog(false)
    }
  }, 2500)
}

void boot()
