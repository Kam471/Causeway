// Settings → Add-ons. The backend owns paths, validation and all changes.
// Keep these controls out of the frequent download progress redraws.
import { invoke } from '@tauri-apps/api/core'
import { plainError } from './addons-data'
import './vise.css'

type Kind = 'plugin' | 'script' | 'package'
type Item = { kind: Kind; name: string; enabled: boolean; conflict: boolean }
type Shelf = { version: string | null; packages: boolean; customLayout: boolean; items: Item[] }

const known: Record<string, [string, string]> = {
  'nativesettings.asi': ['NativeSettings', 'Extra settings in the pause menu'],
  'vise-menu.asi': ['VISE menu', 'In-game tools and script controls'],
  'vise-mnk.asi': ['Mouse and keyboard', 'VISE input support'],
  'vise-luau.asi': ['Luau', 'Runs scripts and package scripts'],
  'vise-textures.asi': ['Textures', 'Custom textures for mods'],
  'vise-vfs.asi': ['File overrides', 'Redirects files for installed mods'],
  'vise-console.asi': ['Console', 'Developer console'],
  'hello.asi': ['Hello', 'Example plugin'],
}
const headings: Record<Kind, string> = { plugin: 'Plugins', package: 'Packages', script: 'Scripts' }
const key = (m: Item) => m.kind + '/' + m.name
const title = (m: Item) => m.kind === 'plugin' ? known[m.name.toLowerCase()]?.[0] || m.name : m.name
const text = (v: string) => v.replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!)
let shelf: Shelf | null = null
let refreshPending = false
let open = false
let busy = false
let error = ''
let note = ''
let filter = ''
let confirming = ''

function row(m: Item): string {
  const id = text(key(m))
  const name = text(title(m))
  const detail = m.kind === 'plugin' && known[m.name.toLowerCase()]?.[1]
  const description = detail ? '<small>' + text(detail) + '</small>' : ''
  const prompt = confirming === key(m)
  const action = m.enabled ? 'Disable' : 'Enable'
  const control = m.conflict ? '<span class="cw-addon-err">Two copies</span>' :
    '<button type="button" role="switch" aria-checked="' + m.enabled + '" aria-label="' + name + '" title="' + action + ' ' + name +
    '" class="vm-switch" data-vm="toggle" data-id="' + id + '"' + (busy ? ' disabled' : '') + '><i></i>' + (m.enabled ? 'On' : 'Off') + '</button>'
  return '<div class="vm-item" data-on="' + m.enabled + '"><div><strong>' + name + '</strong>' + description +
    (name !== text(m.name) ? '<code>' + text(m.name) + '</code>' : '') + '</div>' + control +
    (prompt ? '<div class="vm-ask"><p>This ' + m.kind + ' can run code. Only enable it if you trust its source.</p>' +
      '<button type="button" class="btn sm ghost" data-vm="cancel" data-id="' + id + '">Cancel</button>' +
      '<button type="button" class="btn sm" data-vm="confirm" data-id="' + id + '">Enable ' + name + '</button></div>' : '') + '</div>'
}

function itemsHtml(): string {
  if (!shelf) return ''
  if (shelf.customLayout) return '<p class="setting-desc">You use custom VISE folders. Manage those files directly in VISE.</p>'
  if (!shelf.items.length) return '<p class="setting-desc">No VISE mods found. Install VISE below or add your own files, then refresh.</p>'
  const items = shelf.items.filter(m => (m.name + ' ' + title(m) + ' ' + m.kind).toLowerCase().includes(filter.trim().toLowerCase()))
  if (!items.length) return '<p class="setting-desc">No mods match your search.</p>'
  return (['plugin', 'script', 'package'] as Kind[]).map(kind => {
    const group = items.filter(m => m.kind === kind)
    return group.length ? '<section><h4>' + headings[kind] + '</h4><div class="vm-grid">' + group.map(row).join('') + '</div></section>' : ''
  }).join('')
}

function inner(): string {
  const active = shelf?.items.filter(m => m.enabled).length ?? 0
  const hasLuau = shelf?.items.some(m => m.name.toLowerCase() === 'vise-luau.asi' && m.enabled)
  const warnings: string[] = []
  if (shelf?.items.some(m => m.conflict)) warnings.push('A mod exists in both folders. Keep one copy to change its state.')
  if (!hasLuau && shelf?.items.some(m => m.enabled && m.kind !== 'plugin')) warnings.push('Luau is off. Scripts need this plugin to run.')
  const badge = shelf && !shelf.customLayout ? active + ' of ' + shelf.items.length + ' on' : ''
  return `
    <div class="vm-top"><button class="vm-disclosure" type="button" data-vm="open" aria-controls="vm-body" aria-expanded="${open}">
      <span>VISE mods${shelf?.version ? ' <small>' + text(shelf.version) + '</small>' : ''}</span>
      <span>${badge || 'Manage' } <b aria-hidden="true">${open ? '−' : '+'}</b></span>
    </button></div>
    <div id="vm-body"${open ? '' : ' hidden'}>
      <div class="vm-tools">
        <button type="button" class="btn sm ghost" data-vm="refresh"${busy ? ' disabled' : ''}>Refresh</button>
        ${shelf && (shelf.items.length || shelf.version) ? '<button type="button" class="btn sm ghost" data-vm="folder">Open folder</button>' : ''}
        ${shelf && (shelf.items.length >= 9 || filter) ? '<input type="search" data-vm-search aria-label="Find a mod" placeholder="Find a mod" value="' + text(filter) + '">' : ''}
      </div>
      <p class="setting-desc">Changes apply next launch. Off moves the item into its .disabled folder. Your settings stay in place.</p>
      <div class="vm-status" aria-live="polite">${error ? '<p role="alert" class="cw-addon-err">' + text(error) + '</p>' :
        busy ? 'Checking mods…' : text(note)}${warnings.map(w => '<p class="cw-addon-err">' + text(w) + '</p>').join('')}</div>
      <div id="vm-items">${itemsHtml()}</div>
    </div>`
}

export function viseHtml(): string {
  return '<section id="cw-vise">' + inner() + '</section>'
}

function render(action?: string, id?: string): void {
  const host = document.getElementById('cw-vise')
  if (!host) return
  const prev = document.activeElement
  const refocus = prev === document.body || host.contains(prev)
  host.innerHTML = inner()
  if (!action || !refocus) return
  Array.from(host.querySelectorAll<HTMLButtonElement>('[data-vm]')).find(b =>
    b.dataset.vm === action && (b.dataset.id || '') === (id || ''))?.focus({ preventScroll: true })
}

async function request(item?: Item): Promise<void> {
  if (busy) return
  const id = item && key(item)
  busy = true
  error = note = confirming = ''
  render()
  try {
    shelf = item ? await invoke<Shelf>('vise_toggle', { kind: item.kind, name: item.name, enabled: !item.enabled }) :
      await invoke<Shelf>('vise_mods')
    if (item) {
      note = title(item) + (item.enabled ? ' disabled.' : ' enabled.')
      window.dispatchEvent(new CustomEvent('cw-addons-changed', { detail: { from: 'vise' } }))
    }
  } catch (e) {
    error = plainError(e)
    if (!item) shelf = null
  } finally {
    busy = false
    if (refreshPending && open) {
      refreshPending = false
      void request()
    } else render(item ? 'toggle' : 'refresh', id)
  }
}

export function refreshVise(): void {
  // An install may finish after navigation or while a scan is in flight.
  // Refresh the model even if the open shelf is temporarily off screen.
  if (!open) shelf = null
  else if (busy) refreshPending = true
  else void request()
}

export function initVise(): void {
  document.addEventListener('input', e => {
    if (!(e.target instanceof HTMLInputElement && e.target.matches('#cw-vise [data-vm-search]'))) return
    filter = e.target.value
    confirming = ''
    const list = document.getElementById('vm-items')
    if (list) list.innerHTML = itemsHtml()
  })
  document.addEventListener('click', e => {
    const btn = (e.target as HTMLElement | null)?.closest<HTMLButtonElement>('#cw-vise [data-vm]')
    if (!btn || busy) return
    const { vm, id } = btn.dataset
    const item = shelf?.items.find(m => key(m) === id)
    if (vm === 'open') {
      open = !open
      confirming = filter = ''
      render('open')
      if (open) void request()
    } else if (vm === 'refresh') void request()
    else if (vm === 'folder') {
      void invoke('open_folder', { which: 'vise' }).catch(e => { error = plainError(e); render('folder') })
    } else if (vm === 'cancel') {
      confirming = ''
      render('toggle', id)
    } else if (item && !item.conflict) {
      if (vm === 'toggle' && !item.enabled) {
        confirming = key(item)
        render('cancel', id)
      } else if (vm === 'toggle' || (vm === 'confirm' && confirming === id)) void request(item)
    }
  })
}
