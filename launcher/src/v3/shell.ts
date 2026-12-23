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

export function renderShell(root: HTMLElement): void {
  const ver = state.snap?.version || '3.0.0'
  const diagBadge = todoBadgeCount()
  const gpuLine = gpuFooterLine()
  const gpuTone = state.hw?.gpu?.name || state.runs.some(r => r.summary.gpu) ? 'ok' : ''

  let bodyHtml = ''
  switch (state.nav) {
    case 'play': bodyHtml = renderPlay(); break
    case 'graphics': bodyHtml = renderGraphics(); break
    case 'controller': bodyHtml = renderController(); break
    case 'mods': bodyHtml = renderMods(); break
    case 'diagnostics': bodyHtml = renderDiagnostics(); break
    case 'settings': bodyHtml = renderSettings(); break
  }

  // Preserve scroll position on main content container across re-renders of the same nav
  const prevMain = root.querySelector<HTMLElement>('.v3-main')
  const prevNav = root.dataset.activeNav
  const prevScroll = prevMain && prevNav === state.nav ? prevMain.scrollTop : 0
  root.dataset.activeNav = state.nav

  root.innerHTML = `
    <div class="v3-app${state.railCollapsed ? ' rail-collapsed' : ''}" data-testid="v3-app">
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
                class="v3-nav-item${state.nav === item.id ? ' active' : ''}"
                data-nav="${item.id}"
                data-testid="nav-${item.id}"
                aria-current="${state.nav === item.id ? 'page' : 'false'}"
                title="${esc(item.label)}"
              >
                ${item.icon}
                <span class="v3-nav-label">${esc(item.label)}</span>
                ${item.id === 'diagnostics' && diagBadge > 0 ? `<span class="v3-nav-badge">${diagBadge}</span>` : ''}
              </button>
            `).join('')}
          </nav>
          <div class="v3-rail-footer">
            <div class="v3-rail-gpu" title="${esc(gpuLine)}">
              <span class="v3-dot ${gpuTone}"></span>
              <span>${esc(gpuLine)}</span>
            </div>
            <button
              type="button"
              class="v3-nav-item${state.nav === 'settings' ? ' active' : ''}"
              data-nav="settings"
              data-testid="nav-settings"
              aria-current="${state.nav === 'settings' ? 'page' : 'false'}"
              title="Settings"
            >
              ${icons.settings}
              <span class="v3-nav-label">Settings</span>
            </button>
            <div class="v3-rail-meta-row">
              <span class="v3-rail-ver">v${esc(ver)}</span>
              <button type="button" class="v3-icon-btn" data-action="toggle-rail" data-testid="rail-collapse" aria-label="${state.railCollapsed ? 'Expand sidebar' : 'Collapse sidebar'}" title="${state.railCollapsed ? 'Expand sidebar' : 'Collapse sidebar'}">
                ${icons.collapse}
              </button>
            </div>
          </div>
        </aside>
        <main class="v3-main" id="v3-main">
          ${bodyHtml}
        </main>
      </div>
    </div>
  `

  const newMain = root.querySelector<HTMLElement>('.v3-main')
  if (newMain && prevScroll > 0) newMain.scrollTop = prevScroll

  // Shell bindings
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

  // Page bindings
  switch (state.nav) {
    case 'play': bindPlay(root); break
    case 'graphics': bindGraphics(root); break
    case 'controller': bindController(root); break
    case 'mods': bindMods(root); break
    case 'diagnostics': bindDiagnostics(root); break
    case 'settings': bindSettings(root); break
  }
}
