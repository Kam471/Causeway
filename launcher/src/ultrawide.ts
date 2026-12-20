import { invoke } from '@tauri-apps/api/core'
import { plainError } from './addons-data'
import { adjustments, horizontalGuide, percentage, uwSliders, widePreview, type Options, type SliderName, type OutputPlan, type OutputHint } from './ultrawide-options'
import './ultrawide.css'

interface View { revision: string; fields: Options; canUndo: boolean; resolution?: OutputPlan }
let display: () => OutputHint | undefined = () => undefined
let current: View | undefined
let draft: Options = {}
let open = false
let working = false
let message = ''
let error = ''
const fields = () => ({ ...current?.fields, ...draft })
const changes = () => adjustments(current?.fields || {}, draft)
const dirty = () => Object.keys(changes()).length !== 0
const esc = (v: string) => v.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;')

export function uwButton() {
  return `<button class="btn sm ghost" type="button" aria-controls="uw-editor" data-uw="toggle" aria-expanded="${open}">${open ? 'Close' : 'Adjust'}</button>`
}

function planView() {
  return widePreview(current?.resolution, display())
}

function selectedRange(data: Options, ratio: string | null | undefined): boolean {
  return !!ratio && Number(data.safezone_min_x) === Number(ratio)
}

function fovDefault(data: Options, key: SliderName) {
  return key === 'fov_scale' && !data[key] ? 'Default' : percentage(data, key) + '%'
}

function slider(k: SliderName, inactive = false) {
  const [label, min, max] = uwSliders[k]
  const value = percentage(fields(), k)
  const shown = fovDefault(fields(), k)
  return `<div class="uw-row">
    <label for="uw-${k}">${label}${inactive ? ' <small>Saved only</small>' : ''}</label><output for="uw-${k}">${shown}</output>
    <input type="range" id="uw-${k}" min="${min}" max="${max}" step="any" value="${value}" data-uw-range="${k}" aria-valuetext="${shown}"${inactive ? ' aria-describedby="uw-mode"' : ''}>
    <button type="button" class="uw-reset" data-uw="reset" data-key="${k}" aria-label="Reset ${label.toLowerCase()} to the add-on default">Reset</button>
  </div>`
}

function contents() {
  const notice = error ? '<p role="alert" class="cw-addon-err">' + esc(error) + '</p>' :
    '<p role="status" class="uw-note">' + esc(message) + '</p>'
  if (!current) return (working ? '<p>Reading uw-options.ini…</p>' : notice +
    '<button class="btn sm" type="button" data-uw="reload">Read again</button>')
  const f = fields()
  const mode = planView()
  const x = percentage(f, 'safezone_min_x'), y = percentage(f, 'safezone_min_y')
  return `<fieldset ${working ? 'disabled' : ''}>
    <legend>Ultrawide display</legend>
    <p class="uw-off">VI-Ultrawide is disabled. Saved changes wait until you enable it.</p>
    <div class="uw-grid">
      <div>
        <div class="uw-screen" aria-hidden="true" style="aspect-ratio:${mode.w} / ${mode.h}"><div style="width:${x}%;height:${y}%"><i></i><b></b></div></div>
        <p class="uw-caption">${mode.title}<span id="uw-width">${horizontalGuide(mode, f)}</span></p>
        <div class="uw-quick" role="group" aria-label="Safe zone slider limits">
          <button type="button" class="btn sm ghost" data-uw="center" aria-pressed="${selectedRange(f, mode.center)}" aria-describedby="uw-help"${mode.center ? '' : ' hidden'}>16∶9 range</button>
          <button type="button" class="btn sm ghost" data-uw="cinema" aria-pressed="${selectedRange(f, mode.cinema)}" aria-describedby="uw-help"${mode.cinema ? '' : ' hidden'}>21∶9 range</button>
          <button type="button" class="btn sm ghost" data-uw="original">Original</button>
        </div>
      </div>
      <div>${slider('safezone_min_x')}${slider('safezone_min_y')}</div>
    </div>
    <p id="uw-help">To match this width, save and open <strong>Settings → Display → Safe Zone</strong> in the game. Move the horizontal slider all the way left.</p>
    <div class="uw-grid">${slider('fov_scale')}${slider('hud_scale', mode.layer)}</div>
    <p id="uw-mode">${mode.detail} The editor leaves resolution and upscaling alone.</p>
    <label class="uw-art">Loading artwork
      <select data-uw-art><option value="fit">Fit the whole image</option><option value="fill" ${f.loading_art === 'fill' ? 'selected' : ''}>Fill the screen</option></select>
    </label>
    <div class="uw-actions">
      <button type="button" class="btn sm" data-uw="apply" ${dirty() ? '' : 'disabled'}>Save for next run</button>
      <button type="button" class="btn sm ghost" data-uw="reload">${dirty() ? 'Discard and reload' : 'Reload'}</button>
      ${current.canUndo ? '<button type="button" class="btn sm ghost" title="Restore the previous file while the launcher is open" data-uw="undo"' + (dirty() ? ' disabled' : '') + '>Undo last save</button>' : ''}
    </div>
    ${notice}
  </fieldset>`
}

export function uwEditor() {
  return `<div id="uw-editor" ${open ? '' : 'hidden'}>${open ? contents() : ''}</div>`
}

function redraw() {
  const box = document.getElementById('uw-editor')
  if (box) box.outerHTML = uwEditor()
  const toggle = document.querySelector<HTMLButtonElement>('[data-uw="toggle"]')
  if (toggle) {
    toggle.textContent = open ? 'Close' : 'Adjust'
    toggle.setAttribute('aria-expanded', String(open))
  }
}

// Moving a thumb must not replace the control under the pointer. Updating the
// stored draft also preserves the input if game verification redraws Add-ons.
function update(box: HTMLElement) {
  const data = fields()
  message = ''
  const status = box.querySelector<HTMLElement>('.uw-note')
  if (status) status.textContent = ''
  const rect = box.querySelector<HTMLElement>('.uw-screen > div')
  if (rect) {
    rect.style.width = percentage(data, 'safezone_min_x') + '%'
    rect.style.height = percentage(data, 'safezone_min_y') + '%'
  }
  const guide = box.querySelector<HTMLElement>('#uw-width')
  const view = planView()
  if (guide) guide.textContent = horizontalGuide(view, data)
  for (const key of ['center', 'cinema'] as const) {
    box.querySelector('[data-uw="' + key + '"]')?.setAttribute('aria-pressed', String(selectedRange(data, view[key])))
  }
  box.querySelectorAll<HTMLInputElement>('[data-uw-range]').forEach(input => {
    const value = percentage(data, input.dataset.uwRange as SliderName)
    input.value = String(value)
    const shown = fovDefault(data, input.dataset.uwRange as SliderName)
    input.setAttribute('aria-valuetext', shown)
    input.closest('.uw-row')!.querySelector('output')!.textContent = shown
  })
  const submit = box.querySelector<HTMLButtonElement>('[data-uw="apply"]')
  const undo = box.querySelector<HTMLButtonElement>('[data-uw="undo"]')
  const reload = box.querySelector<HTMLButtonElement>('[data-uw="reload"]')
  const modified = dirty()
  if (submit) submit.disabled = !modified
  if (undo) undo.disabled = modified
  if (reload) reload.textContent = modified ? 'Discard and reload' : 'Reload'
}

async function request(op: 'reload' | 'apply' | 'undo') {
  if (working || (op !== 'reload' && !current) || (op === 'apply' && !dirty()) || (op === 'undo' && dirty())) return
  working = true
  error = message = ''
  redraw()
  try {
    const value = op === 'reload' ? await invoke<View>('ultrawide_read') :
      await invoke<View>('ultrawide_edit', { change: { op, revision: current!.revision, ...(op === 'apply' ? { edits: changes() } : {}) } })
    if (!value?.revision || !value?.fields) throw new Error('Could not read uw-options.ini.')
    current = value
    draft = {}
    message = op === 'undo' ? 'Restored the previous file.' : op === 'apply' ? 'Saved for the next run with VI-Ultrawide enabled.' : ''
  } catch (e) {
    error = plainError(e)
  } finally {
    working = false
    redraw()
  }
}

export function initUltrawide(getDisplay: () => OutputHint | undefined) {
  display = getDisplay
  document.addEventListener('keydown', e => {
    const input = e.target as HTMLInputElement
    if (!input?.matches?.('[data-uw-range]') || input.disabled || working || e.altKey || e.ctrlKey || e.metaKey) return
    const step: Record<string, number> = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1, PageUp: 5, PageDown: -5 }
    if (!Object.hasOwn(step, e.key)) return
    e.preventDefault()
    input.valueAsNumber = Math.round(input.valueAsNumber) + step[e.key]
    input.dispatchEvent(new Event('input', { bubbles: true }))
  })
  document.addEventListener('click', e => {
    const btn = (e.target as Element)?.closest<HTMLButtonElement>('button[data-uw]')
    if (!btn || btn.disabled) return
    const op = btn.dataset.uw
    if (op === 'toggle') {
      open = !open
      if (open && !working && !dirty()) void request('reload')
      else redraw()
      return
    }
    if (working) return
    if (op === 'reload' || op === 'apply' || op === 'undo') {
      void request(op)
      return
    }
    const box = btn.closest<HTMLElement>('#uw-editor')
    if (!box || !current) return
    if (op === 'reset' && Object.hasOwn(uwSliders, btn.dataset.key || '')) draft[btn.dataset.key as SliderName] = ''
    if (op === 'center' || op === 'cinema') {
      const ratio = planView()[op]
      if (ratio) draft.safezone_min_x = ratio
    }
    if (op === 'original') draft.safezone_min_x = draft.safezone_min_y = ''
    update(box)
  })
  document.addEventListener('input', e => {
    const input = e.target as HTMLInputElement
    if (working || !current || !input?.matches?.('[data-uw-range], [data-uw-art]')) return
    const box = input.closest<HTMLElement>('#uw-editor')
    if (!box) return
    if (input.hasAttribute('data-uw-art')) draft.loading_art = input.value
    else {
      const k = input.dataset.uwRange as SliderName
      if (!Object.hasOwn(uwSliders, k) || !Number.isFinite(input.valueAsNumber)) return
      const whole = Math.round(input.valueAsNumber)
      draft[k] = whole === percentage(current.fields, k) ? current.fields[k] ?? '' : String(whole / 100)
    }
    update(box)
  })
}
