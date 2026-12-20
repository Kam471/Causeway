import type { Op } from './features'
import { coastArt } from './coast'
import { anchors, defaultLayout, dragAxis, panelEdits, percent, swatches } from './panel-layout'
import type { Layout, Tint } from './panel-layout'
import './panel-editor.css'

type View = 'monitor' | 'compact'
type Editor = { trend: boolean; sensors: boolean; pacing: boolean; saved: Layout; draft: Layout; view: View; open: boolean }
let editor: Editor | undefined

const title = (s: string) => s[0].toUpperCase() + s.slice(1).replace('-', ' ')
const choice = (group: string, value: string, label: string) =>
  `<button type="button" class="seg-btn" data-${group}="${value}" aria-pressed="false">${label}</button>`
const range = (id: string, label: string, min: number, max: number) =>
  `<label class="pe-range"><span>${label} <output for="pe-${id}"></output></span>
    <input type="range" id="pe-${id}" min="${min}" max="${max}" step="1" aria-label="${label}"></label>`

function sample(guide: boolean, latency: boolean) {
  return `<button type="button" id="pe-sample" aria-describedby="pe-help">
    <span class="pe-shade"></span>
    <span class="pe-strip"><b>37 FPS</b> <i>FG 111</i> <span class="pe-low">27.0 ms　1% 28</span></span>
    <span class="pe-face">
      <span class="pe-mast"><strong><i>▟</i> CAUSEWAY</strong> Streamline 3× <span id="pe-period" hidden></span><i>F9</i></span>
      <span class="pe-rates">
        <span>Rendered<b>37 <small>FPS</small></b></span>
        <span>Reported output<b><i>111</i> <small>FPS</small></b></span>
      </span>
      <span class="pe-plot">
        <span><span>Frame <b>27.0 ms</b></span><span>1% <b>28</b></span><span>0.1% <b>24</b></span></span>
        <svg viewBox="0 0 296 45" aria-hidden="true"><path d="M0 14H296 M0 30H296" stroke="#afc8df44"/>
          <path d="M0 28L8 28 16 25 24 28 32 25 40 27 48 23 56 28 64 27 72 16 80 28 88 26 96 28 104 24 112 29 120 26 128 24 136 28 144 21 152 28 160 26 168 26 176 12 184 28 192 26 200 27 208 26 216 26 224 27 232 19 240 28 248 24 256 26 264 25 272 28 280 25 288 26 296 25" fill="none" stroke="#76ebcb" stroke-width="2.8"/>
          <path class="pe-peaks" d="M72 16V3 M176 12V1 M232 19V10" stroke="#ffc770" stroke-width="2.8"/></svg>
      </span>
      <span class="pe-gauges"><span>CPU <b>32%</b></span><span>GPU <b>96%</b></span><span>VRAM <b>9.3 GB</b></span></span>
      <span class="pe-sensors"><span>GPU sensors</span><b></b></span>
      <span class="pe-distribution">
        <span>Render intervals <i>120 samples · ms</i></span>
        <span><span>P50 <b>27.0</b></span><span>P95 <b>33.8</b></span><span>P99 <b>39.4</b></span><span>Max <b>58.2</b></span></span>
      </span>
      ${guide ? '<span class="pe-guide"><span class="pe-stat">P95 <b>33.8 ms</b></span><span class="pe-slow">&gt;50 ms <b>1</b></span>' + (latency ? '<span>PC <b>52 ms</b></span>' : '') + '<span>+5.8 GB</span></span>' : ''}
    </span>
  </button>`
}

export function panelHtml(layout: Layout, start: string, guide: boolean, latency: boolean, enabled: boolean, locked: boolean, undo: boolean, pacing = false, sensors = false, trend = false) {
  // The monitor may redraw after other settings change. Keep an edit until
  // the layout itself changes, including when a profile replaces the layout.
  if (!editor || editor.trend !== trend || editor.sensors !== sensors || editor.pacing !== pacing || panelEdits(editor.saved, layout).length) {
    editor = { trend, pacing, sensors, saved: layout, draft: { ...layout }, open: editor?.open ?? false,
      view: editor?.view ?? (start === 'mini' || !enabled ? 'compact' : 'monitor') }
  }
  return `<details id="panel-editor" ${editor.open ? 'open' : ''}>
    <summary><span>Design the F9 panel</span><small id="pe-summary"></small></summary>
    <div class="pe-body">
      <div class="pe-toolbar"><div class="segmented" role="group" aria-label="Preview view">
        ${choice('view', 'monitor', 'Monitor')}${choice('view', 'compact', 'Compact')}
      </div><span>Enlarged preview · sample readings</span></div>
      <div class="pe-screen"><img src="${coastArt}" alt="" draggable="false">
        <div class="pe-area">${sample(guide, latency)}</div>
      </div>
      <div class="pe-position"><span id="pe-help">Drag the panel or use arrow keys. Shift moves 5%.</span>
      <output id="pe-coords"></output></div>
      <div class="pe-anchors" role="group" aria-label="Snap to a position">
        ${anchors.map(([key]) => choice('anchor', key, title(key))).join('')}
      </div>
      <div class="pe-range-grid">${range('scale', 'Size', 50, 200)}${range('opacity', 'Shade', 0, 100)}</div>
      <div class="pe-toolbar pe-skin"><span>Tint <strong id="pe-tone"></strong></span>
        <div class="pe-colors" role="group" aria-label="Panel tint">
        ${(Object.keys(swatches) as Tint[]).map(tint =>
          `<button type="button" title="${title(tint)}" aria-label="${title(tint)}" data-tint="${tint}" aria-pressed="false"
          style="background:linear-gradient(45deg,${swatches[tint].join(',')})"></button>`).join('')}
        </div>
      </div>
      <div id="pe-rows"><div class="pe-toolbar"><span>Monitor rows</span>
        <div class="segmented" role="group" aria-label="Monitor rows">
          ${choice('rows', 'full', 'All')}${choice('rows', 'graph', 'Graph')}${choice('rows', 'rates', 'FPS only')}
        </div>
      </div>
      ${trend ? '<div id="pe-history"><label class="pe-sensor-row">Graph history<select id="pe-seconds" aria-describedby="pe-span-hint">' +
        '<option value="0">120 frames</option><option value="6">6 seconds</option><option value="12">12 seconds</option>' +
        '<option value="30">30 seconds</option></select></label>' +
        '<p class="pe-why" id="pe-span-hint">The line averages render times. Amber marks slow peaks. P95 still uses up to 120 frames.</p></div>' : ''}
      ${pacing ? '<label class="pe-pacing"><input id="pe-pacing" type="checkbox"> Frame intervals in milliseconds</label>' +
          '<p class="pe-why" id="pe-why">Streamline shows render intervals. With the footer on, you can count renders over 50 ms. Direct providers show submission gaps when available. Amber marks values over 1.5 times the median.</p>' : ''}
      ${sensors ? '<label class="pe-sensor-row">GPU sensors<select id="pe-sensors">' +
        '<option value="0">Off</option><option value="temp">Temperature</option><option value="power">Power</option>' +
        '<option value="1">Both</option></select></label>' +
        '<p class="pe-why" id="pe-sensors-hint">Requires one matching NVIDIA GPU. Unavailable readings stay hidden.</p>' : ''}
      </div>
      <label id="pe-detail"><input type="checkbox"> Frame time and 1% low on compact</label>
      <p class="pe-caption">${!enabled ? 'Turn on FPS monitor in Switches to use the monitor view. ' : ''}${locked
        ? 'Close the game before saving.'
        : 'The two views share size, tint, shade and position. Choose the starting view above.'}</p>
      <div class="pe-actions">
        <button type="button" class="btn sm ghost" id="pe-reset">Reset layout</button>
        ${undo ? '<button type="button" class="btn sm ghost" data-action="undo-last"' + (locked ? ' disabled' : '') + '>Undo last change</button>' : ''}
        <button type="button" class="btn sm" id="pe-cancel">Discard</button>
        <button type="button" class="btn sm primary" id="pe-save" disabled>Save layout</button>
      </div>
    </div>
  </details>`
}

export function wirePanel(locked: () => boolean, save: (ops: Op[]) => Promise<void>) {
  const panel = document.querySelector<HTMLDetailsElement>('#panel-editor')
  const state = editor
  if (!panel || !state) return
  const el = <T extends HTMLElement = HTMLElement>(key: string) => panel.querySelector<T>('#pe-' + key)!
  const area = panel.querySelector<HTMLElement>('.pe-area')!
  const face = el('sample')
  const actions = Array.from(panel.querySelectorAll<HTMLButtonElement>('button[aria-pressed]'))
  const detail = el('detail').querySelector('input')!
  const seconds = panel.querySelector<HTMLSelectElement>('#pe-seconds')
  const pacing = panel.querySelector<HTMLInputElement>('#pe-pacing')
  const sensors = panel.querySelector<HTMLSelectElement>('#pe-sensors')
  const commit = el<HTMLButtonElement>('save')
  const discard = el<HTMLButtonElement>('cancel')
  panel.ontoggle = () => { if (panel.isConnected) state.open = panel.open }
  const update = () => {
    const d = state.draft
    const dirty = panelEdits(state.saved, d).length > 0
    const anchor = anchors.find(([, x, y]) => x === d.x && y === d.y)?.[0]
    const coords = d.x + '% across · ' + d.y + '% down'
    el('coords').textContent = coords
    face.setAttribute('aria-label', 'Move panel, ' + coords)
    el('summary').textContent = (anchor ? title(anchor) : d.x + ' × ' + d.y) + ' · ' + d.scale + '%' + (dirty ? ' · Unsaved' : '')
    el('tone').textContent = title(d.tint)
    face.dataset.view = state.view
    face.dataset.rows = d.rows
    face.dataset.detail = String(d.detail)
    const [a,b] = swatches[d.tint]
    face.style.setProperty('--pe-color', 'linear-gradient(30deg,' + a + ' 20%,' + b + ')')
    face.style.setProperty('--pe-alpha', String(Math.min(.96, d.opacity * (state.view === 'compact' ? .009 : .0175))))
    face.style.setProperty('--pe-size', String(d.scale / 100))
    face.style.left = d.x + '%'
    face.style.top = d.y + '%'
    face.style.transform = `translate(-${d.x}%, -${d.y}%)`
    for (const key of ['scale', 'opacity'] as const) {
      const input = el<HTMLInputElement>(key)
      input.value = String(d[key])
      input.setAttribute('aria-valuetext', d[key] + '%')
      input.parentElement!.querySelector('output')!.textContent = d[key] + '%'
    }
    detail.checked = d.detail
    if (seconds) {
      const timed = d.seconds !== '0'
      seconds.value = d.seconds
      el('history').hidden = d.rows === 'rates'
      el('span-hint').hidden = !timed
      face.dataset.timed = String(timed)
      el('period').hidden = !timed || d.rows === 'rates'
      el('period').textContent = timed ? d.seconds + ' s' : ''
    }
    face.dataset.pacing = String(d.pacing && !!pacing)
    if (pacing) {
      pacing.checked = d.pacing
      el('why').hidden = !d.pacing
    }
    if (sensors) {
      sensors.value = d.sensors
      const on = d.sensors !== '0'
      face.dataset.sensors = String(on)
      el('sensors-hint').hidden = !on
      face.querySelector('.pe-sensors b')!.textContent = d.sensors === 'temp' ? '65 °C'
        : d.sensors === 'power' ? '224 W' : '65 °C    224 W'
    }
    el('rows').hidden = state.view === 'compact'
    el('detail').hidden = state.view === 'monitor'
    for (const btn of actions) {
      const attr = btn.dataset
      btn.setAttribute('aria-pressed', String(!!(attr.anchor && attr.anchor === anchor) ||
        attr.view === state.view || attr.tint === d.tint || attr.rows === d.rows))
    }
    discard.disabled = !dirty
    commit.disabled = !dirty || locked()
  }
  for (const button of actions) button.onclick = () => {
    const { view, tint, anchor, rows } = button.dataset
    if (view) state.view = view as View
    if (tint && Object.hasOwn(swatches, tint)) state.draft.tint = tint as Tint
    if (rows) state.draft.rows = rows as Layout['rows']
    const dest = anchors.find(([key]) => key === anchor)
    if (dest) { state.draft.x = dest[1]; state.draft.y = dest[2] }
    update()
  }
  for (const key of ['scale', 'opacity'] as const) {
    const input = el<HTMLInputElement>(key)
    input.oninput = () => { state.draft[key] = input.valueAsNumber; update() }
  }
  if (seconds) seconds.onchange = () => {
    const v = seconds.value
    state.draft.seconds = v === '6' || v === '12' || v === '30' ? v : '0'
    update()
  }
  if (sensors) sensors.onchange = () => {
    const v = sensors.value
    state.draft.sensors = v === '1' || v === 'temp' || v === 'power' ? v : '0'
    update()
  }
  if (pacing) pacing.onchange = () => { state.draft.pacing = pacing.checked; update() }
  detail.onchange = () => { state.draft.detail = detail.checked; update() }
  let drag: { id: number; dx: number; dy: number } | undefined
  face.onpointerdown = event => {
    if (!event.isPrimary || event.button !== 0 || drag) return
    const bounds = face.getBoundingClientRect()
    drag = { id: event.pointerId, dx: event.clientX - bounds.left, dy: event.clientY - bounds.top }
    face.setPointerCapture(event.pointerId)
  }
  face.onlostpointercapture = () => { drag = undefined }
  face.onpointermove = event => {
    if (!drag || event.pointerId !== drag.id) return
    const bounds = area.getBoundingClientRect()
    const rect = face.getBoundingClientRect()
    const d = state.draft
    d.x = dragAxis(event.clientX, drag.dx, bounds.left, bounds.width - rect.width, d.x)
    d.y = dragAxis(event.clientY, drag.dy, bounds.top, bounds.height - rect.height, d.y)
    update()
  }
  face.onkeydown = event => {
    const step = event.shiftKey ? 5 : 1
    const d = state.draft
    switch (event.key) {
      case 'ArrowRight': d.x = percent(d.x + step); break
      case 'ArrowLeft': d.x = percent(d.x - step); break
      case 'ArrowDown': d.y = percent(d.y + step); break
      case 'ArrowUp': d.y = percent(d.y - step); break
      default: return
    }
    event.preventDefault()
    event.stopPropagation()
    update()
  }
  el('reset').onclick = () => { state.draft = { ...defaultLayout }; update() }
  discard.onclick = () => { state.draft = { ...state.saved }; update() }
  commit.onclick = async () => {
    const ops = panelEdits(state.saved, state.draft)
    if (locked() || !ops.length) return
    commit.disabled = true
    await save(ops)
    if (panel.isConnected) update()
  }
  update()
}
