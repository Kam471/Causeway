// Causeway 3.0.0 V3 — Ctrl+K Command Palette (reusing pure ../command.ts search & scoring)

import {
  buildCommandIndex,
  moveSelection,
  paletteCurrentValue,
  searchCommands,
  type CommandItem,
} from '../command'
import { featureOf, stateText } from '../features'
import { ipc } from './ipc'
import { jumpToSwitch, navigate, state } from './state'
import { esc, toast } from './utils'

let overlayEl: HTMLElement | null = null

export function isPaletteOpen(): boolean {
  return overlayEl !== null
}

export function closePalette(): void {
  overlayEl?.remove()
  overlayEl = null
}

function buildItems(): CommandItem[] {
  const switches = (state.snap?.switches ?? []).map(sw => {
    const f = featureOf(sw)
    return {
      name: sw.name,
      label: f.label,
      hint: f.hint,
      section: sw.section || f.group,
      currentValue: paletteCurrentValue(sw.name, stateText(sw, f, sw.eff), sw.eff.on),
    }
  })

  const pages = [
    { id: 'play', label: 'Play', keywords: 'home launch preset' },
    { id: 'graphics:display', label: 'Graphics · Display & Quality', keywords: 'hdr vram upscaler dlss' },
    { id: 'graphics:ingame', label: 'Graphics · In-game Settings', keywords: 'f10 ini native' },
    { id: 'graphics:switches', label: 'Graphics · Pro Switches', keywords: 'larp env developer' },
    { id: 'controller', label: 'Controller & DualSense', keywords: 'pad dualsense bluetooth haptics' },
    { id: 'mods:addons', label: 'Mods & Saves · Add-ons & VISE', keywords: 'mods plugins mfg' },
    { id: 'mods:profiles', label: 'Mods & Saves · Profiles & Saves', keywords: 'backup restore profile' },
    { id: 'diagnostics:sessions', label: 'Diagnostics · Sessions & Hitch Coach', keywords: 'fps hitch recap' },
    { id: 'diagnostics:console', label: 'Diagnostics · Live Console', keywords: 'log errors' },
    { id: 'diagnostics:setup', label: 'Diagnostics · PC Setup & Shaders', keywords: 'cache shaders precompile' },
    { id: 'settings', label: 'Settings', keywords: 'about update scale' },
  ]

  return buildCommandIndex(switches, pages)
}

function runCommand(item: CommandItem): void {
  closePalette()
  if (item.kind === 'switch' && item.switchName) {
    jumpToSwitch(item.switchName)
    return
  }
  if (item.kind === 'page' && item.tab) {
    const [nav, sub] = item.tab.split(':')
    navigate(nav as typeof state.nav, sub)
    return
  }
  switch (item.action) {
    case 'support':
    case 'compare-runs':
    case 'refresh-recap':
      navigate('diagnostics', 'sessions'); break
    case 'f10-edit':
      navigate('graphics', 'ingame'); break
    case 'pad-test':
      navigate('controller'); break
    case 'open-logs':
      void ipc.openFolder('logs').catch(e => toast(String(e), 'bad')); break
    case 'check-updates':
      navigate('settings'); break
    case 'switches-tag':
      navigate('graphics', 'switches'); break
    case 'export-logs':
    case 'copy-support-report':
    case 'copy-diagnostics':
      void ipc.exportLogs(state.hw?.gpu?.name || '', []).then(p => toast(`Saved ${p}`, 'ok')).catch(e => toast(String(e), 'bad'))
      break
    case 'fg-streamline':
    case 'fg-ngx':
      navigate('graphics', 'display'); break
    default:
      navigate('play')
  }
}

export function openPalette(): void {
  if (overlayEl) return
  const all = buildItems()
  let query = ''
  let selected = 0
  let hits = searchCommands(all, '')

  const overlay = document.createElement('div')
  overlay.className = 'v3-overlay'
  overlay.dataset.testid = 'command-palette'
  overlay.innerHTML = `
    <div class="v3-palette" role="dialog" aria-modal="true" aria-label="Command palette">
      <input class="v3-palette-input" type="search" placeholder="Jump to any view, action or switch…" autocomplete="off" data-testid="palette-input">
      <div class="v3-palette-list" role="listbox"></div>
    </div>
  `
  overlayEl = overlay
  document.body.appendChild(overlay)

  const input = overlay.querySelector<HTMLInputElement>('.v3-palette-input')!
  const list = overlay.querySelector<HTMLElement>('.v3-palette-list')!

  const renderList = () => {
    hits = searchCommands(all, query).slice(0, 14)
    if (selected >= hits.length) selected = Math.max(0, hits.length - 1)
    list.innerHTML = hits.length
      ? hits.map((item, i) => `
          <button type="button" class="v3-palette-item${i === selected ? ' active' : ''}" role="option" aria-selected="${i === selected}" data-idx="${i}">
            <div>
              <div class="v3-palette-title">${esc(item.title)}</div>
              <div class="v3-palette-sub">${esc(item.subtitle)}</div>
            </div>
            <span class="v3-pill">${esc(item.kind)}</span>
          </button>
        `).join('')
      : `<div class="v3-empty">No matching commands or switches.</div>`

    list.querySelectorAll<HTMLButtonElement>('[data-idx]').forEach(btn => {
      btn.addEventListener('click', () => {
        const item = hits[Number(btn.dataset.idx)]
        if (item) runCommand(item)
      })
    })
  }

  renderList()
  input.focus()

  input.addEventListener('input', () => {
    query = input.value
    selected = 0
    renderList()
  })

  overlay.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      e.preventDefault()
      closePalette()
    } else if (e.key === 'ArrowDown') {
      e.preventDefault()
      selected = moveSelection(selected, 1, hits.length)
      renderList()
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      selected = moveSelection(selected, -1, hits.length)
      renderList()
    } else if (e.key === 'Enter') {
      e.preventDefault()
      const item = hits[selected]
      if (item) runCommand(item)
    }
  })

  overlay.addEventListener('click', e => {
    if (e.target === overlay) closePalette()
  })
}
