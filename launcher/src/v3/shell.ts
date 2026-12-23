// Causeway 3.0.0 V3 — frameless titlebar, collapsible 196px/56px left rail, and route host

import { icons } from '../icons'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { navigate, state, toggleRail } from './state'
import { openPalette } from './palette'
import type { NavId } from './types'
import { esc, shortGpuName } from './utils'
import { renderPlay, bindPlay } from './play'
import { renderGraphics, bindGraphics } from './graphics'
import { renderController, bindController } from './controller'
import { renderMods, bindMods } from './mods'
import { renderDiagnostics, bindDiagnostics } from './diagnostics'
import { renderSettings, bindSettings } from './settings'

const padIcon = `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="1.8" y="4.2" width="12.4" height="7.6" rx="3.4"/><path d="M5.2 6.6v2.8M3.8 8h2.8"/><circle cx="10.6" cy="7.2" r=".7" fill="currentColor" stroke="none"/><circle cx="12" cy="8.7" r=".7" fill="currentColor" stroke="none"/></svg>`

const NAV_ITEMS: { id: NavId; label: string; icon: string }[] = [
  { id: 'play', label: 'Play', icon: icons.play },
  { id: 'graphics', label: 'Graphics', icon: icons.toggles },
  { id: 'controller', label: 'Controller', icon: padIcon },
  { id: 'mods', label: 'Mods & Saves', icon: icons.stack },
  { id: 'diagnostics', label: 'Diagnostics', icon: icons.monitor },
]

function todoBadgeCount(): number {
  if (!state.checks) return 0
  return state.checks.filter(c => c.tone === 'bad' || c.tone === 'warn').length
}

function gpuFooterLine(): string {
  if (state.hw?.gpu?.name) {
    const vram = state.hw.gpu.vramMb >= 1024 ? ` · ${Math.round(state.hw.gpu.vramMb / 1024)} GB` : ''
    return `${shortGpuName(state.hw.gpu.name)}${vram}`
  }
  const latest = state.runs.find(r => r.summary.gpu)?.summary.gpu
  if (latest) return latest.split('·')[0].trim()
  return 'Hardware pending'
}

interface FocusSnapshot {
  selector: string
  selStart: number | null
  selEnd: number | null
  selDir: 'forward' | 'backward' | 'none' | null
}

function captureFocus(container: HTMLElement): FocusSnapshot | null {
  const el = document.activeElement
  if (!(el instanceof HTMLElement) || !container.contains(el)) return null

  let selector = ''
  if (el.hasAttribute('data-sw-search')) selector = '[data-sw-search]'
  else if (el.hasAttribute('data-f10-search')) selector = '[data-f10-search]'
  else if (el.hasAttribute('data-log-search')) selector = '[data-log-search]'
  else if (el.hasAttribute('data-profile-input')) selector = '[data-profile-input]'
  else if (el.hasAttribute('data-install-input')) selector = '[data-install-input]'
  else if (el.dataset.featNum) selector = `[data-feat-num="${CSS.escape(el.dataset.featNum)}"]`
  else if (el.dataset.dsRange) selector = `[data-ds-range="${CSS.escape(el.dataset.dsRange)}"]`
  else if (el.dataset.testid) selector = `[data-testid="${CSS.escape(el.dataset.testid)}"]`
  else return null

  const isText = el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement
  let selStart: number | null = null
  let selEnd: number | null = null
  let selDir: 'forward' | 'backward' | 'none' | null = null
  if (isText) {
    try {
      selStart = el.selectionStart
      selEnd = el.selectionEnd
      selDir = el.selectionDirection
    } catch {}
  }
  return { selector, selStart, selEnd, selDir }
}

function restoreFocus(container: HTMLElement, snap: FocusSnapshot | null): void {
  if (!snap) return
  const next = container.querySelector<HTMLElement>(snap.selector)
  if (!next) return
  next.focus({ preventScroll: true })
  if (
    (next instanceof HTMLInputElement || next instanceof HTMLTextAreaElement) &&
    snap.selStart !== null &&
    snap.selEnd !== null
  ) {
    try {
      next.setSelectionRange(snap.selStart, snap.selEnd, snap.selDir ?? undefined)
    } catch {}
  }
}

let lastBodyHtml = ''

function mountChrome(root: HTMLElement, ver: string): void {
  root.innerHTML = `
    <div class="v3-app" data-testid="v3-app">
      <header class="v3-titlebar" data-tauri-drag-region>
        <div class="v3-tb-brand" data-tauri-drag-region>
          ${icons.causeway}
          <span data-tauri-drag-region>Causeway</span>
        </div>
        <div class="v3-tb-center" data-tauri-drag-region>
          <button type="button" class="v3-cmd-trigger" data-action="open-palette" data-testid="cmd-trigger" aria-label="Open command palette">
            ${icons.search}
            <span>Search switches, actions…</span>
            <span class="v3-kbd">Ctrl+K</span>
          </button>
        </div>
        <div class="v3-win-controls">
          <button type="button" class="v3-win-btn" data-win="min" aria-label="Minimize">${icons.winMin}</button>
          <button type="button" class="v3-win-btn" data-win="max" aria-label="Maximize">${icons.winMax}</button>
          <button type="button" class="v3-win-btn close" data-win="close" aria-label="Close">${icons.winClose}</button>
        </div>
      </header>
      <div class="v3-body">
        <aside class="v3-rail" aria-label="Navigation">
          <nav class="v3-nav">
            ${NAV_ITEMS.map(item => `
              <button
                type="button"
                class="v3-nav-item"
                data-nav="${item.id}"
                data-testid="nav-${item.id}"
                aria-current="false"
                title="${esc(item.label)}"
              >
                ${item.icon}
                <span class="v3-nav-label">${esc(item.label)}</span>
                ${item.id === 'diagnostics' ? `<span class="v3-nav-badge" data-diag-badge style="display:none">0</span>` : ''}
              </button>
            `).join('')}
          </nav>
          <div class="v3-rail-footer">
            <div class="v3-rail-gpu" data-rail-gpu title="">
              <span class="v3-dot" data-rail-gpu-dot></span>
              <span data-rail-gpu-text></span>
            </div>
            <button
              type="button"
              class="v3-nav-item"
              data-nav="settings"
              data-testid="nav-settings"
              aria-current="false"
              title="Settings"
            >
              ${icons.settings}
              <span class="v3-nav-label">Settings</span>
            </button>
            <div class="v3-rail-meta-row">
              <span class="v3-rail-ver" data-rail-ver>v${esc(ver)}</span>
              <button type="button" class="v3-icon-btn" data-action="toggle-rail" data-testid="rail-collapse" aria-label="Collapse sidebar" title="Collapse sidebar">
                ${icons.collapse}
              </button>
            </div>
          </div>
        </aside>
        <main class="v3-main" id="v3-main"></main>
      </div>
    </div>
  `

  root.querySelectorAll<HTMLButtonElement>('[data-nav]').forEach(btn => {
    btn.addEventListener('click', () => navigate(btn.dataset.nav as NavId))
  })
  root.querySelector('[data-action="open-palette"]')?.addEventListener('click', () => openPalette())
  root.querySelector('[data-action="toggle-rail"]')?.addEventListener('click', () => toggleRail())

  root.querySelectorAll<HTMLButtonElement>('[data-win]').forEach(btn => {
    btn.addEventListener('click', () => {
      try {
        const w = getCurrentWindow()
        const act = btn.dataset.win
        if (act === 'min') void w.minimize()
        else if (act === 'max') void w.toggleMaximize()
        else if (act === 'close') void w.close()
      } catch {}
    })
  })
  lastBodyHtml = ''
}

export function renderShell(root: HTMLElement): void {
  const ver = state.snap?.version || '3.0.0'
  const diagBadge = todoBadgeCount()
  const gpuLine = gpuFooterLine()
  const gpuTone = state.hw?.gpu?.name || state.runs.some(r => r.summary.gpu) ? 'ok' : ''

  if (!root.querySelector('#v3-main')) {
    mountChrome(root, ver)
  }

  // Update persistent shell chrome in-place (zero titlebar/sidebar blink)
  const appEl = root.querySelector<HTMLElement>('.v3-app')
  appEl?.classList.toggle('rail-collapsed', state.railCollapsed)

  root.querySelectorAll<HTMLButtonElement>('[data-nav]').forEach(btn => {
    const active = btn.dataset.nav === state.nav
    btn.classList.toggle('active', active)
    btn.setAttribute('aria-current', active ? 'page' : 'false')
  })

  const badgeEl = root.querySelector<HTMLElement>('[data-diag-badge]')
  if (badgeEl) {
    badgeEl.style.display = diagBadge > 0 ? '' : 'none'
    badgeEl.textContent = String(diagBadge)
  }

  const gpuWrap = root.querySelector<HTMLElement>('[data-rail-gpu]')
  const gpuDot = root.querySelector<HTMLElement>('[data-rail-gpu-dot]')
  const gpuText = root.querySelector<HTMLElement>('[data-rail-gpu-text]')
  if (gpuWrap) gpuWrap.title = gpuLine
  if (gpuDot) gpuDot.className = `v3-dot${gpuTone ? ` ${gpuTone}` : ''}`
  if (gpuText) gpuText.textContent = gpuLine

  const verEl = root.querySelector<HTMLElement>('[data-rail-ver]')
  if (verEl) verEl.textContent = `v${ver}`

  const collapseBtn = root.querySelector<HTMLButtonElement>('[data-action="toggle-rail"]')
  if (collapseBtn) {
    const label = state.railCollapsed ? 'Expand sidebar' : 'Collapse sidebar'
    collapseBtn.setAttribute('aria-label', label)
    collapseBtn.title = label
  }

  let bodyHtml = ''
  switch (state.nav) {
    case 'play': bodyHtml = renderPlay(); break
    case 'graphics': bodyHtml = renderGraphics(); break
    case 'controller': bodyHtml = renderController(); break
    case 'mods': bodyHtml = renderMods(); break
    case 'diagnostics': bodyHtml = renderDiagnostics(); break
    case 'settings': bodyHtml = renderSettings(); break
  }

  const main = root.querySelector<HTMLElement>('#v3-main')!
  const prevNav = root.dataset.activeNav
  const sameNav = prevNav === state.nav
  root.dataset.activeNav = state.nav

  if (sameNav && bodyHtml === lastBodyHtml) {
    return
  }

  const prevScroll = sameNav ? main.scrollTop : 0
  const focusSnap = sameNav ? captureFocus(main) : null

  main.classList.toggle('v3-enter', !sameNav)
  main.innerHTML = bodyHtml
  lastBodyHtml = bodyHtml

  // Page bindings
  switch (state.nav) {
    case 'play': bindPlay(main); break
    case 'graphics': bindGraphics(main); break
    case 'controller': bindController(main); break
    case 'mods': bindMods(main); break
    case 'diagnostics': bindDiagnostics(main); break
    case 'settings': bindSettings(main); break
  }

  if (prevScroll > 0) main.scrollTop = prevScroll
  restoreFocus(main, focusSnap)
}
