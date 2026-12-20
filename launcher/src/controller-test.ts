import { channels, Drift, emptyPad, legacyFilter, padOps, preview, rawFilter, readFace, readSample, rounded, type Face, type Sample, type Setting } from './controller-filter.ts'
import type { Op } from './features.ts'
import './controller-test.css'

export type ControllerTest = {
  host: HTMLElement
  initial: Setting
  legacy: string
  canTune: boolean
  canSwap: boolean
  running: () => boolean
  save: (ops: Op[]) => Promise<boolean>
  closed: (saved: boolean) => void
}

const names = { left: 'Left stick', right: 'Right stick', trigger: 'Triggers' }
const words: Record<Face, string> = { off: 'Standard', ab: 'Swap A and B', xy: 'Swap X and Y', both: 'Swap both pairs' }
const pct = (v: number) => Math.round(v * 100) + '%'
const svg = (side: 'left' | 'right') => `
<figure aria-label="${names[side]}">
 <figcaption>${names[side]} <span data-level="${side}">—</span></figcaption>
 <svg viewBox="-60 -60 120 120" aria-hidden="true">
  <circle class="ct-edge" r="54"/><circle class="ct-tick" r="27"/>
  <path d="M-54 0H54 M0 -54V54"/><circle class="ct-radius" r="12" data-radius="${side}"/>
  <circle class="ct-out" r="3.6" data-dot="${side}-out"/><circle class="ct-in" r="5.6" data-dot="${side}-in"/>
 </svg>
 <div class="ct-trigger"><span>${side === 'left' ? 'LT' : 'RT'}</span><div><i></i><b></b></div><span data-trigger>—</span></div>
</figure>`

function contents() {
  return `
  <header><h2 id="ct-title">Test your controller</h2>
    <select class="select-native" id="ct-source" aria-label="Controller for preview" hidden></select>
    <button type="button" aria-label="Close controller test" class="btn ghost" data-ct="cancel">×</button>
  </header>
  <div class="ct-scroll">
    <div class="ct-connect"><span id="ct-state" role="status"></span>
      <div class="ct-legend"><span>Input</span><span>Preview</span></div>
    </div>
    <div class="ct-plots">
      ${svg('left')}
      <div class="ct-face" role="img" aria-label="Face button preview">
        <span data-face="3">Y</span><span data-face="2">X</span><span data-face="1">B</span><span data-face="0">A</span>
      </div>
      ${svg('right')}
    </div>
    <div class="ct-bar"><strong>Dead zones</strong>
      <select class="select-native" id="ct-mode" aria-label="Response">
        <option value="legacy">Existing filter</option><option value="raw">Off</option>
        <option value="cut">Custom</option><option value="smooth">Smooth</option>
      </select>
      <button type="button" class="btn sm" data-ct="measure" disabled>Measure drift</button>
    </div>
    <div class="ct-ranges">
      ${channels.map(k => `<label>${names[k]}<span data-number="${k}"></span>
        <input type="range" data-channel="${k}" min="0" max="90" step="1" aria-label="${names[k]} dead zone"></label>`).join('')}
    </div>
    <p id="ct-note"></p>
    <div class="ct-bar ct-layout">
      <div><label for="ct-pairs">Face buttons</label><p>Applies to all gamepads, including F10. Keyboard bindings stay the same.</p></div>
      <select class="select-native" id="ct-pairs">${Object.entries(words).map(([key, name]) => `<option value="${key}">${name}</option>`).join('')}</select>
    </div>
    <p class="ct-message" role="status"></p>
  </div>
  <footer><span id="ct-delta"></span><button type="button" class="btn sm ghost" data-ct="cancel">Cancel</button><button type="button" class="btn primary" data-ct="apply" disabled>Apply</button></footer>`
}

export function openControllerTest(opts: ControllerTest) {
  if (document.querySelector('dialog.controller-test')) return
  const dialog = document.createElement('dialog')
  dialog.className = 'controller-test'
  dialog.setAttribute('aria-labelledby', 'ct-title')
  dialog.innerHTML = contents()
  opts.host.append(dialog)
  const find = <T extends Element = HTMLElement>(selector: string) => dialog.querySelector<T>(selector)!
  const mode = find<HTMLSelectElement>('#ct-mode')
  const pairs = find<HTMLSelectElement>('#ct-pairs')
  const source = find<HTMLSelectElement>('#ct-source')
  const btn = (key: string) => find<HTMLButtonElement>(`[data-ct="${key}"]`)
  const measure = btn('measure'), apply = btn('apply')
  const state = find('#ct-state'), message = find('.ct-message')
  const sliders = channels.map(k => ({ k, input: find<HTMLInputElement>(`[data-channel="${k}"]`), label: find(`[data-number="${k}"]`) }))
  const dials = (['left', 'right'] as const).map((side, i) => ({
    side, i, inDot: find<SVGCircleElement>(`[data-dot="${side}-in"]`), outDot: find<SVGCircleElement>(`[data-dot="${side}-out"]`),
    raw: dialog.querySelectorAll<HTMLElement>('.ct-trigger i')[i],
    bar: dialog.querySelectorAll<HTMLElement>('.ct-trigger b')[i],
    value: dialog.querySelectorAll<HTMLElement>('[data-trigger]')[i],
    level: find(`[data-level="${side}"]`),
  }))
  const dots = [...dialog.querySelectorAll<HTMLElement>('[data-face]')]
  const legacy = legacyFilter(opts.legacy)
  const before = opts.initial
  let draft: Setting = structuredClone(before)
  let drift: Drift | null = null
  let last: Sample | null = null
  let timer = 0, sourceKey = '', loadedKey = '', writing = false, saved = false, paused = false
  const empty = emptyPad()
  const filter = () => draft.tune ?? legacy
  const text = (el: Element, s: string) => { if (el.textContent !== s) el.textContent = s }
  // A resting controller often returns the same values for minutes.
  // Keep sampling for calibration without rewriting the SVG at 30 Hz.
  function fresh(data: Sample | null) {
    if (data === last) return false
    if (!data || !last) return true
    return data.buttons !== last.buttons || data.left[0] !== last.left[0] ||
      data.left[1] !== last.left[1] || data.right[0] !== last.right[0] ||
      data.right[1] !== last.right[1] || data.triggers[0] !== last.triggers[0] ||
      data.triggers[1] !== last.triggers[1]
  }
  function paint(data: Sample | null) {
    last = data
    const p = data ?? empty
    const next = preview(p, filter(), draft.face)
    for (const d of dials) {
      const raw = p[d.side], out = next[d.side]
      d.inDot.setAttribute('transform', `translate(${raw[0] * 54},${raw[1] * 54})`)
      d.outDot.setAttribute('transform', `translate(${out[0] * 54},${out[1] * 54})`)
      text(d.level, data ? `${pct(Math.hypot(...raw))} → ${pct(Math.hypot(...out))}` : '—')
      d.raw.style.transform = 'scaleX(' + p.triggers[d.i] + ')'
      d.bar.style.transform = 'scaleX(' + next.triggers[d.i] + ')'
      text(d.value, data ? pct(next.triggers[d.i]) : '—')
    }
    for (const dot of dots) {
      const bit = 1 << Number(dot.dataset.face)
      dot.classList.toggle('ct-hit', !!(bit & next.buttons))
      dot.classList.toggle('ct-down', !!(bit & p.buttons))
    }
  }

  function refresh() {
    const t = filter()
    const measuring = !!drift
    if (!draft.tune) mode.value = 'legacy'
    else mode.value = t.smooth ? 'smooth' : channels.some(k => t[k]) ? 'cut' : 'raw'
    mode.disabled = measuring || !opts.canTune || writing
    pairs.value = draft.face
    pairs.disabled = !opts.canSwap || writing || measuring
    for (const { k, input, label } of sliders) {
      input.value = String(Math.round(t[k]))
      input.disabled = !opts.canTune || measuring || writing
      const shown = Number(t[k].toFixed(1)) + '%'
      label.textContent = shown
      input.setAttribute('aria-valuetext', shown)
      if (k !== 'trigger') find(`[data-radius="${k}"]`).setAttribute('r', String(t[k] * 0.54))
    }
    find('#ct-note').textContent = !opts.canTune ? 'Custom dead zones require layer v55.' :
      mode.value === 'legacy' ? 'Uses the existing Pad dead zone setting. Moving a slider starts a separate override.' :
      mode.value === 'smooth' ? 'Output rises gradually from the edge of each dead zone to full travel.' :
      mode.value === 'raw' ? 'Passes stick and trigger input through, including drift.' :
      'Input inside each dead zone is ignored. Outside it the original strength is kept.'
    const dirty = padOps(before, draft)
    const lock = opts.running()
    const edits = dirty.length
    find('#ct-delta').textContent = lock ? 'Close the game to apply.' : edits ? 'Preview only · next launch' : 'Current settings'
    apply.disabled = !edits || measuring || writing || lock
    measure.disabled = !last || !opts.canTune || writing || measuring || paused
    source.disabled = writing || measuring
    dialog.querySelectorAll<HTMLButtonElement>('[data-ct="cancel"]').forEach(b => { b.disabled = writing })
    paint(last)
  }

  function interrupt(reason: string) {
    if (!drift) return
    drift = null
    message.textContent = reason
    refresh()
  }

  let lastLock = opts.running()
  function poll() {
    if (!dialog.isConnected) { finish(); return }
    if (!dialog.open) return
    const lock = opts.running()
    const active = document.hasFocus() && !document.hidden && !lock && !writing
    if (!active) {
      if (!paused || lastLock !== lock) {
        lastLock = lock
        pause('Measurement stopped. Return to the preview to try again.')
      }
      timer = window.setTimeout(poll, 300)
      return
    }
    let blocked = false
    let pads: Gamepad[] = []
    try {
      pads = [...navigator.getGamepads()].filter((p): p is Gamepad => !!p && !!readSample(p))
    } catch { blocked = true }
    const key = pads.map(p => p.index).join(',')
    if (key !== sourceKey) {
      const choice = source.value
      sourceKey = key
      source.replaceChildren(...pads.map(p => new Option('Controller ' + (p.index + 1), String(p.index))))
      if (pads.some(p => String(p.index) === choice)) source.value = choice
    }
    source.hidden = pads.length < 2
    const selected = pads.find(p => String(p.index) === source.value)
    const which = selected ? selected.index + '/' + selected.id : ''
    const changed = loadedKey !== which || paused || lock !== lastLock
    paused = false
    lastLock = lock
    if (changed) {
      loadedKey = which
      interrupt('Controller changed. Measure again.')
      state.classList.toggle('ct-live', !!selected)
    }
    text(state, blocked ? 'Controller preview unavailable in this window.' :
      selected ? 'Controller ' + (selected.index + 1) + ' connected' : 'Press a button on a standard gamepad to connect.')
    const sample = selected ? readSample(selected) : null
    if (fresh(sample)) paint(sample)
    if (changed) refresh()
    if (drift) {
      const result = drift.read(performance.now(), sample)
      if (result.status === 'done') {
        draft.tune = { ...result.result, smooth: filter().smooth }
        drift = null
        message.textContent = 'Suggested from the largest movement at rest plus 2%. Test the preview before applying.'
        refresh()
      } else if (result.status === 'measuring') {
        message.textContent = 'Leave the sticks and triggers at rest. Measuring ' + result.percent + '%'
      } else {
        interrupt(result.status === 'moving'
          ? 'Too much movement. Release all controls and try again or adjust the sliders.'
          : 'The reading was interrupted. Try again.')
      }
    }
    timer = window.setTimeout(poll, selected ? 32 : 350)
  }

  mode.addEventListener('change', () => {
    const type = mode.value
    const base = rounded(filter())
    if (!channels.some(k => base[k])) Object.assign(base, { left: 8, right: 8, trigger: 4 })
    draft.tune = type === 'legacy' ? null : type === 'raw' ? rawFilter() : { ...base, smooth: type === 'smooth' }
    message.textContent = ''
    refresh()
  })
  pairs.addEventListener('change', () => { draft.face = readFace(pairs.value); refresh() })
  for (const { k, input } of sliders) {
    input.addEventListener('input', () => {
      draft.tune = { ...rounded(filter()), [k]: Number(input.value) }
      message.textContent = ''
      refresh()
    })
  }
  measure.addEventListener('click', () => {
    if (!last || drift || writing || !opts.canTune || opts.running()) return
    drift = new Drift(performance.now())
    message.textContent = 'Release the sticks and triggers.'
    refresh()
  })
  apply.addEventListener('click', async () => {
    if (writing || drift || opts.running()) return
    const ops = padOps(before, draft)
    if (!ops.length) return
    writing = true
    refresh()
    try {
      saved = await opts.save(ops)
      if (saved) dialog.close()
      else message.textContent = 'Settings could not be saved. Close the preview and check your current settings.'
    } catch {
      message.textContent = 'Could not save these choices. Close and reopen the controller test to refresh.'
    } finally {
      writing = false
      if (!saved) refresh()
    }
  })
  for (const el of dialog.querySelectorAll('[data-ct="cancel"]')) {
    el.addEventListener('click', () => { if (!writing) dialog.close() })
  }
  dialog.addEventListener('cancel', ev => { if (writing) ev.preventDefault() })
  function finish() {
    window.clearTimeout(timer)
    window.removeEventListener('blur', blurred)
    window.removeEventListener('gamepaddisconnected', lost)
    dialog.removeEventListener('close', finish)
    dialog.remove()
    opts.closed(saved)
  }
  function pause(reason: string) {
    paused = true
    sourceKey = ''
    interrupt(reason)
    state.textContent = opts.running() ? 'Preview paused during play' : 'Preview paused'
    state.classList.remove('ct-live')
    paint(null)
    refresh()
  }
  const blurred = () => pause('Measurement stopped when the window lost focus.')
  const lost = (ev: GamepadEvent) => {
    // A replacement can have the same slot and product name as the old pad.
    if (loadedKey.startsWith(String(ev.gamepad.index) + '/')) {
      pause('Controller disconnected. Measure again.')
      loadedKey = ''
    }
  }
  dialog.addEventListener('close', finish)
  window.addEventListener('blur', blurred)
  window.addEventListener('gamepaddisconnected', lost)
  refresh()
  dialog.showModal()
  poll()
}
