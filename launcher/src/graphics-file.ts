// Graphics files are reviewed by the native allowlist. Only the normalized
// fields it returns can reach the preview, download or save request.
import { featureOf, stateText } from './features.ts'
import type { Snapshot } from './types.ts'

type Choice = { name: string; value: string }
export type GraphicsFile = { format: 'causeway-graphics-1'; frameRate: number | null; choices: Choice[] }
export type GraphicsReview = { graphics: GraphicsFile; skipped: number }
export type FilePanel = {
  source: string
  name: string
  request?: {
    expected: string
    cap: string
    from?: { name: string; revision: string }
    mode: 'in' | 'out'
    review?: GraphicsReview
  }
}

export const MAX_FILE_BYTES = 16 * 1024

export function fileCurrent(s: Snapshot, panel: FilePanel): boolean {
  const r = panel.request
  if (!r) return true
  if (s.reviewKey !== r.expected) return false
  if (r.mode === 'in') return true
  const p = r.from
  return p ? s.profiles.some(a => a.name === p.name && a.revision === p.revision) : r.cap === s.frameRate
}

export function freshName(s: Snapshot): string {
  const names = new Set(s.profiles.map(p => p.name.toLowerCase()))
  for (let i = 1; ; i++) {
    const name = 'Imported graphics' + (i === 1 ? '' : ' ' + i)
    if (!names.has(name.toLowerCase())) return name
  }
}

export function graphicsRows(s: Snapshot, file: GraphicsFile): [string, string][] {
  const result: [string, string][] = []
  for (const c of file.choices) {
    const sw = s.switches.find(k => k.name === c.name)
    const f = sw && featureOf(sw)
    const v = { on: !!c.value, val: '"' + c.value + '"' }
    const pretty = c.name === 'LARP_FRAME_GENERATOR' && c.value === 'ngx' ? 'Direct NGX'
      : c.name === 'LARP_UPSCALER_SCALE' && c.value ? Number((Number(c.value) * 100).toFixed(2)) + '%'
      : sw && f ? stateText(sw, f, v) : c.value || 'Unset'
    const text = c.name === 'LARP_FSR_PRE_EXPOSURE' && !c.value ? 'Game default'
      : c.name === 'LARP_RR_SPEC_ALBEDO' && !c.value ? 'Bare F0' : pretty
    result.push([f?.label ?? c.name, text])
  }
  if (file.frameRate) result.push(['Base frame cap', file.frameRate + ' FPS'])
  return result
}

type Esc = (v: unknown) => string
export function graphicsHtml(s: Snapshot, panel: FilePanel, esc: Esc): string {
  const request = panel.request
  const title = request ? request.mode === 'in' ? 'Create a new profile' : 'Review your export' : 'Share graphics'
  const head = `<div class="gfx-heading"><h4>${title}</h4>
    <button type="button" class="btn sm ghost" data-action="graphics-back">${request ? 'Back' : 'Close'}</button></div>`
  let body: string
  if (!request) {
    const files = s.profiles.map(p => `<option value="${esc(p.name)}"${panel.source === p.name ? ' selected' : ''}>${esc(p.name)}</option>`)
    const missing = panel.source && !s.profiles.some(p => p.name === panel.source)
    body = `<p>Take graphics and a supported frame cap to another PC. Resolution, HDR, folders, controls and co-op details stay local.</p>
      <div class="gfx-actions"><div class="select-wrap"><select id="graphics-source" class="select-native" aria-label="Settings to export">
        <option value="">Current settings</option>${files.join('')}
        ${missing ? '<option selected disabled>Profile unavailable</option>' : ''}
      </select></div>
      <button type="button" class="btn sm" data-action="graphics-export"${missing ? ' disabled' : ''}>Review export</button>
      <button type="button" class="btn sm" data-action="graphics-open">Open file…</button>
      <input hidden type="file" accept=".json,application/json" id="graphics-open" aria-label="Open graphics file"></div>`
  } else if (!request.review) {
    body = '<p role="status">Checking graphics choices…</p>'
  } else {
    const { graphics, skipped } = request.review
    const rows = graphicsRows(s, graphics)
    const cells = rows.map(([key, value]) => `<div><dt>${esc(key)}</dt><dd>${esc(value)}</dd></div>`)
    const mainKeys = ['LARP_UPSCALER', 'LARP_UPSCALER_SCALE', 'LARP_RAY_TRACING',
      'LARP_FRAME_GENERATOR', 'LARP_FRAME_GENERATION']
    const primary = cells.filter((_, i) => !graphics.choices[i] || mainKeys.includes(graphics.choices[i].name))
    const rest = cells.filter((_, i) => graphics.choices[i] && !mainKeys.includes(graphics.choices[i].name))
    const incoming = request.mode === 'in'
    body = `<p>${incoming
      ? 'Keep your current settings and save these changes as a separate profile.'
      : 'Only the choices below go in the file. Custom paths and private settings stay on this PC.'}</p>
      ${skipped ? `<p class="profile-warn">${skipped} skipped. The required runtime or switch is unavailable, or you have a custom folder.</p>` : ''}
      ${primary.length ? `<dl class="gfx-grid">${primary.join('')}</dl>` : ''}
      ${rest.length ? `<details class="gfx-more"${primary.length ? '' : ' open'}><summary>${rest.length} more ${rest.length === 1 ? 'setting' : 'settings'} in the file</summary><dl class="gfx-grid">${rest.join('')}</dl></details>` : ''}
      <div class="gfx-actions">${incoming
        ? `<input type="text" class="input" id="graphics-name" value="${esc(panel.name)}" maxlength="32" autocomplete="off"
          aria-label="Imported profile name" placeholder="New profile name">
          <button type="button" class="btn sm primary" data-action="graphics-save">Save as new profile</button>`
        : '<button type="button" class="btn sm primary" data-action="graphics-download">Save graphics file</button>'}</div>`
  }
  return `<section id="profile-files" class="profile-review" aria-label="Share graphics">${head}${body}</section>`
}
