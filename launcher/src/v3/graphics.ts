// Causeway 3.0.0 V3 — Graphics view (Display & Quality | In-game Settings | Pro Switches)

import {
  boolOn,
  boolOp,
  featureOf,
  GROUPS,
  numberOp,
  numberShown,
  stateText,
  type Feature,
  type Op,
} from '../features'
import { switchMatches } from '../switch-search'
import { framePaths } from '../frame-generation'
import { estimateVramBudget } from '../vram-budget'
import { layerNotes } from '../layer-notes'
import { icons } from '../icons'
import { category, isBoolChoice, menuLabel, resolveDefault, type MenuChoice } from '../f10-choices'
import type { SwitchView } from '../types'
import { ipc } from './ipc'
import { applyOps, loadF10Rows, navigate, resetSwitch, setConsole, state, notify } from './state'
import { esc, openTextModal, toast, unq } from './utils'

let f10Filter = 'All'
let f10Query = ''

function swOf(name: string): SwitchView | undefined {
  return state.snap?.switches.find(s => s.name === name)
}

function effStr(name: string, fallback = ''): string {
  const s = swOf(name)
  if (!s || !s.eff.on) return fallback
  return unq(s.eff.val)
}

function renderVramBar(): string {
  const v = estimateVramBudget(state.snap?.switches ?? [], state.hw?.gpu?.vramMb ?? null, state.screen)
  const badgeTone = v.status === 'over' ? 'bad' : v.status === 'tight' ? 'warn' : 'ok'
  const statusLabel = v.status === 'over' ? 'Over budget' : v.status === 'tight' ? 'Tight' : 'Healthy'
  return `
    <section class="v3-vram" data-testid="vram-headroom-bar">
      <div class="v3-vram-head">
        <div>
          <span style="font-weight:650">VRAM headroom</span>
          <span class="v3-muted v3-num" style="margin-left:8px">${v.usedGb.toFixed(1)} GB of ${v.budgetGb.toFixed(1)} GB budget</span>
        </div>
        <span class="v3-pill ${badgeTone} v3-num">${statusLabel} · ${v.freeGb.toFixed(1)} GB free</span>
      </div>
      <div class="v3-vram-bar" role="img" aria-label="VRAM usage breakdown">
        ${v.segments.map(seg => seg.pct > 0 ? `<div class="v3-vram-seg ${seg.id}" style="width:${seg.pct}%" title="${esc(seg.label)}: ${seg.gb.toFixed(2)} GB"></div>` : '').join('')}
      </div>
      <div class="v3-vram-legend v3-num">
        ${v.segments.filter(seg => seg.id !== 'free' && seg.gb > 0).map(seg => `
          <span class="v3-vram-leg-item">
            <span class="v3-vram-swatch v3-vram-seg ${seg.id}"></span>
            <span>${esc(seg.label)} ${seg.gb.toFixed(1)} GB</span>
          </span>
        `).join('')}
      </div>
    </section>
  `
}

function renderDisplaySub(): string {
  const s = state.snap
  const res = effStr('LARP_RESOLUTION', '')
  const winMode = effStr('LARP_WINDOW_MODE', 'borderless')
  const upscaler = effStr('LARP_UPSCALER', '')
  const scale = effStr('LARP_UPSCALER_SCALE', '0.67')
  const fg = effStr('LARP_FRAME_GENERATION', '0')
  const hdrOn = effStr('LARP_HDR', '0') === '1'
  const uwOn = effStr('LARP_ULTRAWIDE_HUD', '0') === '1'
  const aniso = effStr('LARP_ANISOTROPY', '') === '16'
  const rrRaw = effStr('LARP_RR_RAW', '0') === '1'

  const genSw = swOf('LARP_FRAME_GENERATOR')
  const dirSw = swOf('LARP_STREAMLINE_DIR')
  const paths = framePaths(genSw, dirSw, s?.streamlineFiles)

  const resOptions = ['', '1920x1080', '2560x1440', '3440x1440', '3840x2160', '3840x1080', '5120x1440']
  if (res && !resOptions.includes(res)) resOptions.push(res)

  const scaleOptions = [
    { val: '0.5', label: '0.50× Perf' },
    { val: '0.58', label: '0.58× Bal' },
    { val: '0.67', label: '0.67× Qual' },
    { val: '0.77', label: '0.77× UltraQ' },
    { val: '1.0', label: '1.00× Native' },
  ]

  return `
    ${renderVramBar()}

    <section>
      <div class="v3-group-label">Output & Upscaling</div>
      <div class="v3-list">
        <div class="v3-row">
          <div class="v3-row-text">
            <div class="v3-row-title">Console target</div>
            <div class="v3-row-desc">Series S lowers internal targets for 6–8 GB GPUs</div>
          </div>
          <div class="v3-row-ctrl">
            <div class="v3-seg">
              <button type="button" class="v3-seg-btn${!s?.seriesS ? ' active' : ''}" data-console="x">Series X</button>
              <button type="button" class="v3-seg-btn${s?.seriesS ? ' active' : ''}" data-console="s">Series S</button>
            </div>
          </div>
        </div>

        <div class="v3-row">
          <div class="v3-row-text">
            <div class="v3-row-title">Resolution & Window</div>
            <div class="v3-row-desc">Output size and window presentation mode</div>
          </div>
          <div class="v3-row-ctrl">
            <select class="v3-select v3-num" data-switch-select="LARP_RESOLUTION" aria-label="Resolution">
              ${resOptions.map(o => `<option value="${esc(o)}" ${o === res ? 'selected' : ''}>${o ? esc(o) : 'Auto / Game'}</option>`).join('')}
            </select>
            <select class="v3-select" data-switch-select="LARP_WINDOW_MODE" aria-label="Window mode">
              ${['borderless', 'fullscreen', 'windowed'].map(m => `<option value="${m}" ${m === winMode ? 'selected' : ''}>${m[0].toUpperCase() + m.slice(1)}</option>`).join('')}
            </select>
          </div>
        </div>

        <div class="v3-row">
          <div class="v3-row-text">
            <div class="v3-row-title">Upscaler</div>
            <div class="v3-row-desc">Super Resolution or Ray Reconstruction denoiser</div>
          </div>
          <div class="v3-row-ctrl">
            <div class="v3-seg">
              ${[
                { k: '', l: 'Off' },
                { k: 'dlss', l: 'DLSS' },
                { k: 'dlss-rr', l: 'DLSS-RR' },
                { k: 'fsr', l: 'FSR' },
              ].map(u => `<button type="button" class="v3-seg-btn${upscaler === u.k ? ' active accent' : ''}" data-set-sw="LARP_UPSCALER" data-val="${esc(u.k)}" data-on="${u.k ? '1' : '0'}">${u.l}</button>`).join('')}
            </div>
          </div>
        </div>

        <div class="v3-row">
          <div class="v3-row-text">
            <div class="v3-row-title">Render scale</div>
            <div class="v3-row-desc">Internal resolution multiplier before upscaling</div>
          </div>
          <div class="v3-row-ctrl">
            <select class="v3-select v3-num" data-switch-select="LARP_UPSCALER_SCALE" aria-label="Render scale">
              ${scaleOptions.map(o => `<option value="${o.val}" ${scale === o.val ? 'selected' : ''}>${o.label}</option>`).join('')}
            </select>
          </div>
        </div>

        <div class="v3-row">
          <div class="v3-row-text">
            <div class="v3-row-title">Frame generation</div>
            <div class="v3-row-desc">Generated frames multiplier and provider backend</div>
          </div>
          <div class="v3-row-ctrl">
            <div class="v3-seg">
              ${['0', '2', '3', '4'].map(m => `<button type="button" class="v3-seg-btn v3-num${fg === m ? ' active accent' : ''}" data-set-sw="LARP_FRAME_GENERATION" data-val="${m}" data-on="${m === '0' ? '0' : '1'}">${m === '0' ? 'Off' : `${m}×`}</button>`).join('')}
            </div>
            <div class="v3-seg">
              <button type="button" class="v3-seg-btn${paths.current === 'streamline' ? ' active' : ''}" data-fg-path="streamline" ${paths.plans.streamline ? '' : 'disabled'}>Streamline</button>
              <button type="button" class="v3-seg-btn${paths.current === 'ngx' ? ' active' : ''}" data-fg-path="ngx" ${paths.plans.ngx ? '' : 'disabled'}>NGX</button>
            </div>
          </div>
        </div>
      </div>
    </section>

    <section>
      <div class="v3-group-label">Quality Enhancements</div>
      <div class="v3-list">
        ${renderToggleRow('HDR10 output', 'Enable native HDR10 when Windows HDR is active', 'LARP_HDR', hdrOn, false)}
        ${renderToggleRow('Ultrawide HUD', 'Keep HUD anchored for 32:9 displays', 'LARP_ULTRAWIDE_HUD', uwOn, false)}
        ${renderToggleRow('16× Anisotropic filtering', 'Raise static texture samplers to 16× sharpness', 'LARP_ANISOTROPY', aniso, false, '16')}
        ${renderToggleRow('Beer RR raw reflections', 'Crisp raw ray-traced reflections paired with DLSS-RR', 'LARP_RR_RAW', rrRaw, false)}
      </div>
    </section>
  `
}

function renderToggleRow(
  title: string,
  desc: string,
  swName: string,
  checked: boolean,
  disabled: boolean,
  onVal = '1',
): string {
  const exists = !!swOf(swName)
  return `
    <div class="v3-row">
      <div class="v3-row-text">
        <div class="v3-row-title">${esc(title)}</div>
        <div class="v3-row-desc">${esc(desc)}</div>
      </div>
      <div class="v3-row-ctrl">
        <button
          type="button"
          role="switch"
          class="v3-toggle"
          aria-checked="${checked}"
          aria-label="${esc(title)}"
          data-toggle-sw="${esc(swName)}"
          data-on-val="${esc(onVal)}"
          ${disabled || !exists ? 'disabled' : ''}
        >
          <span class="v3-toggle-state">${checked ? 'On' : 'Off'}</span>
          <span class="v3-toggle-track"><span class="v3-toggle-thumb"></span></span>
        </button>
      </div>
    </div>
  `
}

function renderIngameSub(): string {
  const rows = state.f10Rows
  if (!rows) {
    return `<div class="v3-surface"><div class="v3-empty">Loading in-game settings.ini…</div></div>`
  }
  const filters = ['All', 'Display', 'Picture', 'Controls']
  const q = f10Query.trim().toLowerCase()
  const filtered = rows.filter(r => {
    const cat = category(r.key)
    if (f10Filter !== 'All' && cat !== f10Filter) return false
    if (q && !`${r.label} ${r.key} ${r.variable ?? ''}`.toLowerCase().includes(q)) return false
    return true
  })

  return `
    <div class="v3-toolbar">
      <div class="v3-search">
        ${icons.search}
        <input class="v3-input" type="search" placeholder="Search in-game settings…" value="${esc(f10Query)}" data-f10-search>
      </div>
      <div class="v3-chips">
        ${filters.map(f => `<button type="button" class="v3-chip${f10Filter === f ? ' active' : ''}" data-f10-filter="${f}">${f}</button>`).join('')}
      </div>
    </div>

    <div class="v3-list" data-testid="ingame-settings-list">
      ${filtered.length ? filtered.map(r => renderF10Row(r)).join('') : `<div class="v3-empty">No matching in-game settings.</div>`}
    </div>
  `
}

function renderF10Row(r: MenuChoice): string {
  const sw = r.variable ? swOf(r.variable) : undefined
  const resolved = resolveDefault(r, sw?.eff.on ? sw.eff.val : '')
  const current = r.selected ?? 'default'
  const isBool = isBoolChoice(r)
  const boolChecked = current === 'on' || current === '1' || (current === 'default' && resolved.token === 'on')

  return `
    <div class="v3-row">
      <div class="v3-row-text">
        <div class="v3-row-title">
          <span>${esc(r.label)}</span>
          ${current !== 'default' ? `<span class="v3-pill accent">Override</span>` : ''}
        </div>
        <div class="v3-row-desc">${esc(`Default: ${resolved.label}`)}</div>
      </div>
      <div class="v3-row-ctrl">
        ${isBool ? `
          <button
            type="button"
            role="switch"
            class="v3-toggle"
            aria-checked="${boolChecked}"
            data-f10-bool="${esc(r.key)}"
            ${state.f10Output?.editable === false ? 'disabled' : ''}
          >
            <span class="v3-toggle-state">${boolChecked ? 'On' : 'Off'}</span>
            <span class="v3-toggle-track"><span class="v3-toggle-thumb"></span></span>
          </button>
        ` : `
          <select class="v3-select" data-f10-select="${esc(r.key)}" ${state.f10Output?.editable === false ? 'disabled' : ''}>
            <option value="default" ${current === 'default' ? 'selected' : ''}>Default (${esc(resolved.label)})</option>
            ${r.choices.filter(o => o !== 'default').map(o => `<option value="${esc(o)}" ${current === o ? 'selected' : ''}>${esc(menuLabel(r.key, o))}</option>`).join('')}
          </select>
        `}
      </div>
    </div>
  `
}

function renderSwitchesSub(): string {
  const switches = state.snap?.switches ?? []
  const res = switchMatches(
    switches,
    state.switchQuery,
    state.switchChangedOnly,
    false,
    undefined,
    state.switchShowDev,
  )
  const filteredRows = state.switchGroup === 'all'
    ? res.rows
    : res.rows.filter(r => r.f.group === state.switchGroup)
  const groupChips = [{ id: 'all', label: 'All' }, ...GROUPS.filter(g => g.id !== 'new').map(g => ({ id: g.id, label: g.label.split(' ')[0] }))]

  return `
    <div class="v3-toolbar">
      <div class="v3-search">
        ${icons.search}
        <input class="v3-input" type="search" placeholder="Search all ${switches.length} switches…" value="${esc(state.switchQuery)}" data-sw-search data-testid="switch-search">
      </div>
      <button type="button" class="v3-chip${state.switchChangedOnly ? ' active' : ''}" data-sw-changed data-testid="switch-changed">Changed only</button>
      <button type="button" class="v3-chip${state.switchShowDev ? ' active' : ''}" data-sw-dev data-testid="switch-dev">Developer (${res.devHidden})</button>
    </div>

    <div class="v3-chips">
      ${groupChips.map(g => `<button type="button" class="v3-chip${state.switchGroup === g.id ? ' active' : ''}" data-sw-group="${g.id}">${esc(g.label)}</button>`).join('')}
    </div>

    <div class="v3-list" data-testid="switches-list">
      ${filteredRows.length
        ? filteredRows.map(r => renderSwitchRow(r.s, r.f)).join('')
        : `<div class="v3-empty">No switches match your filters.</div>`}
    </div>
  `
}

function renderSwitchRow(sw: SwitchView, f: Feature): string {
  const c = f.control
  const changed = sw.overridden
  const hi = state.switchHighlight === sw.name
  let ctrl = ''

  if (c.kind === 'bool') {
    const on = boolOn(c, sw.eff)
    ctrl = `
      <button
        type="button"
        role="switch"
        class="v3-toggle"
        aria-checked="${on}"
        aria-label="${esc(f.label)}"
        data-feat-bool="${esc(sw.name)}"
      >
        <span class="v3-toggle-state">${on ? 'On' : 'Off'}</span>
        <span class="v3-toggle-track"><span class="v3-toggle-thumb"></span></span>
      </button>`
  } else if (c.kind === 'number') {
    const val = numberShown(c, sw.eff)
    ctrl = `
      <input
        type="number"
        class="v3-input v3-num"
        style="width:88px"
        value="${esc(val)}"
        placeholder="${esc(c.unset ?? 'auto')}"
        ${c.min !== undefined ? `min="${c.min}"` : ''}
        ${c.max !== undefined ? `max="${c.max}"` : ''}
        ${c.step !== undefined ? `step="${c.step}"` : ''}
        data-feat-num="${esc(sw.name)}"
      >
      ${c.unit ? `<span class="v3-muted" style="font-size:11.5px">${esc(c.unit)}</span>` : ''}`
  } else if (c.kind === 'enum') {
    ctrl = `
      <select class="v3-select" data-feat-enum="${esc(sw.name)}" aria-label="${esc(f.label)}">
        ${c.choices.map((ch, i) => {
          const isCur = ch.on === sw.eff.on && (!ch.on || unq(ch.raw ?? ch.val ?? '') === unq(sw.eff.val))
          return `<option value="${i}" ${isCur ? 'selected' : ''}>${esc(ch.label)}</option>`
        }).join('')}
      </select>`
  } else {
    ctrl = `<span class="v3-pill">${esc(stateText(sw, f, sw.eff))}</span>`
  }

  return `
    <div class="v3-row${hi ? ' v3-highlight-row' : ''}" data-switch-name="${esc(sw.name)}">
      <div class="v3-row-text">
        <div class="v3-row-title">
          <span>${esc(f.label)}</span>
          ${changed ? `<span class="v3-pill accent">Changed</span>` : ''}
          ${f.tier === 'dev' ? `<span class="v3-pill">Dev</span>` : ''}
        </div>
        <div class="v3-row-desc">${esc(f.hint || sw.note || sw.name)}</div>
      </div>
      <div class="v3-row-ctrl">
        ${ctrl}
        <button type="button" class="v3-icon-btn" data-sw-info="${esc(sw.name)}" title="Details for ${esc(sw.name)}" aria-label="Details">i</button>
        ${changed ? `<button type="button" class="v3-icon-btn" data-sw-reset="${esc(sw.name)}" title="Reset to default" aria-label="Reset">${icons.revert}</button>` : ''}
      </div>
    </div>
  `
}

export function renderGraphics(): string {
  const sub = state.graphicsSub
  let content = ''
  if (sub === 'display') content = renderDisplaySub()
  else if (sub === 'ingame') content = renderIngameSub()
  else content = renderSwitchesSub()

  return `
    <div class="v3-page" data-testid="page-graphics">
      <div class="v3-page-head">
        <div>
          <h1 class="v3-page-title">Graphics</h1>
          <p class="v3-page-sub">Display scaling, frame generation, in-game overrides and all ${state.snap?.switches.length ?? 0} layer switches</p>
        </div>
      </div>

      <div class="v3-subtabs" role="tablist">
        <button type="button" role="tab" class="v3-subtab${sub === 'display' ? ' active' : ''}" aria-selected="${sub === 'display'}" data-sub="display" data-testid="sub-display">Display & Quality</button>
        <button type="button" role="tab" class="v3-subtab${sub === 'ingame' ? ' active' : ''}" aria-selected="${sub === 'ingame'}" data-sub="ingame" data-testid="sub-ingame">In-game Settings</button>
        <button type="button" role="tab" class="v3-subtab${sub === 'switches' ? ' active' : ''}" aria-selected="${sub === 'switches'}" data-sub="switches" data-testid="sub-switches">Pro Switches</button>
      </div>

      ${content}
    </div>
  `
}

function renderF10ListHtml(): string {
  const rows = state.f10Rows ?? []
  const q = f10Query.trim().toLowerCase()
  const filtered = rows.filter(r => {
    const cat = category(r.key)
    if (f10Filter !== 'All' && cat !== f10Filter) return false
    if (q && !`${r.label} ${r.key} ${r.variable ?? ''}`.toLowerCase().includes(q)) return false
    return true
  })
  return filtered.length ? filtered.map(r => renderF10Row(r)).join('') : `<div class="v3-empty">No matching in-game settings.</div>`
}

function renderSwitchesListHtml(): string {
  const switches = state.snap?.switches ?? []
  const res = switchMatches(
    switches,
    state.switchQuery,
    state.switchChangedOnly,
    false,
    undefined,
    state.switchShowDev,
  )
  const filteredRows = state.switchGroup === 'all'
    ? res.rows
    : res.rows.filter(r => r.f.group === state.switchGroup)
  return filteredRows.length
    ? filteredRows.map(r => renderSwitchRow(r.s, r.f)).join('')
    : `<div class="v3-empty">No switches match your filters.</div>`
}

function bindF10List(container: HTMLElement): void {
  container.querySelectorAll<HTMLButtonElement>('[data-f10-bool]').forEach(btn => {
    btn.addEventListener('click', async () => {
      const s = state.snap
      if (!s || !state.f10Output) return
      const key = btn.dataset.f10Bool!
      const next = btn.getAttribute('aria-checked') !== 'true'
      try {
        state.snap = await ipc.resetIniRows(state.f10Output.stamp, s.reviewKey, s.frameRate, {
          edits: [{ key, value: next ? 'on' : 'off' }],
        })
        await loadF10Rows()
        toast('Saved in-game setting', 'ok')
      } catch (e) { toast(String(e), 'bad') }
    })
  })
  container.querySelectorAll<HTMLSelectElement>('[data-f10-select]').forEach(sel => {
    sel.addEventListener('change', async () => {
      const s = state.snap
      if (!s || !state.f10Output) return
      try {
        state.snap = await ipc.resetIniRows(state.f10Output.stamp, s.reviewKey, s.frameRate, {
          edits: [{ key: sel.dataset.f10Select!, value: sel.value }],
        })
        await loadF10Rows()
        toast('Saved in-game setting', 'ok')
      } catch (e) { toast(String(e), 'bad') }
    })
  })
}

function bindSwitchList(container: HTMLElement): void {
  container.querySelectorAll<HTMLButtonElement>('[data-feat-bool]').forEach(btn => {
    btn.addEventListener('click', () => {
      const name = btn.dataset.featBool!
      const sw = swOf(name)
      if (!sw) return
      const f = featureOf(sw)
      if (f.control.kind !== 'bool') return
      const nextOn = !boolOn(f.control, sw.eff)
      void applyOps([boolOp(name, f.control, nextOn)])
    })
  })

  container.querySelectorAll<HTMLInputElement>('[data-feat-num]').forEach(inp => {
    inp.addEventListener('change', () => {
      const name = inp.dataset.featNum!
      const sw = swOf(name)
      if (!sw) return
      const f = featureOf(sw)
      if (f.control.kind !== 'number') return
      const op = numberOp(name, f.control, inp.value)
      if (op) void applyOps([op])
    })
  })

  container.querySelectorAll<HTMLSelectElement>('[data-feat-enum]').forEach(sel => {
    sel.addEventListener('change', () => {
      const name = sel.dataset.featEnum!
      const sw = swOf(name)
      if (!sw) return
      const f = featureOf(sw)
      if (f.control.kind !== 'enum') return
      const ch = f.control.choices[Number(sel.value)]
      if (!ch) return
      void applyOps([ch.on ? { name, on: true, val: ch.raw ?? `"${ch.val ?? ''}"` } : { name, on: false }])
    })
  })

  container.querySelectorAll<HTMLButtonElement>('[data-sw-reset]').forEach(btn => {
    btn.addEventListener('click', () => void resetSwitch(btn.dataset.swReset!))
  })

  container.querySelectorAll<HTMLButtonElement>('[data-sw-info]').forEach(btn => {
    btn.addEventListener('click', () => {
      const name = btn.dataset.swInfo!
      const sw = swOf(name)
      if (!sw) return
      const f = featureOf(sw)
      const note = layerNotes[name]
      const text = [
        `${f.label} (${name})`,
        `Current: ${stateText(sw, f, sw.eff)}${sw.overridden ? ' (changed)' : ' (default)'}`,
        '',
        note ? note.simple : f.hint,
        note?.detail ? `\n${note.detail}` : '',
        note?.why ? `\n${note.why}` : '',
        sw.note ? `\nScript note: ${sw.note}` : '',
      ].filter(Boolean).join('\n')
      openTextModal(f.label, text, 'Copy name')
    })
  })
}

export function bindGraphics(root: HTMLElement): void {
  root.querySelectorAll<HTMLButtonElement>('[data-sub]').forEach(btn => {
    btn.addEventListener('click', () => navigate('graphics', btn.dataset.sub))
  })

  // Console mode
  root.querySelectorAll<HTMLButtonElement>('[data-console]').forEach(btn => {
    btn.addEventListener('click', () => void setConsole(btn.dataset.console === 's'))
  })

  // Simple switch selects & segments
  root.querySelectorAll<HTMLSelectElement>('[data-switch-select]').forEach(sel => {
    sel.addEventListener('change', () => {
      const name = sel.dataset.switchSelect!
      const v = sel.value
      const op: Op = v ? { name, on: true, val: `"${v}"` } : { name, on: false }
      void applyOps([op])
    })
  })

  root.querySelectorAll<HTMLButtonElement>('[data-set-sw]').forEach(btn => {
    btn.addEventListener('click', () => {
      const name = btn.dataset.setSw!
      const on = btn.dataset.on === '1'
      const val = btn.dataset.val ?? ''
      void applyOps([on ? { name, on: true, val: `"${val}"` } : { name, on: false }])
    })
  })

  root.querySelectorAll<HTMLButtonElement>('[data-fg-path]').forEach(btn => {
    btn.addEventListener('click', () => {
      const path = btn.dataset.fgPath as 'streamline' | 'ngx'
      const plans = framePaths(swOf('LARP_FRAME_GENERATOR'), swOf('LARP_STREAMLINE_DIR'), state.snap?.streamlineFiles).plans
      const ops = plans[path]
      if (ops) void applyOps(ops, `Frame generator set to ${path === 'streamline' ? 'Streamline' : 'NGX'}`)
    })
  })

  root.querySelectorAll<HTMLButtonElement>('[data-toggle-sw]').forEach(btn => {
    btn.addEventListener('click', () => {
      const name = btn.dataset.toggleSw!
      const cur = btn.getAttribute('aria-checked') === 'true'
      const onVal = btn.dataset.onVal ?? '1'
      void applyOps([!cur ? { name, on: true, val: `"${onVal}"` } : { name, on: false }])
    })
  })

  // In-game settings bindings
  const f10Input = root.querySelector<HTMLInputElement>('[data-f10-search]')
  f10Input?.addEventListener('input', () => {
    f10Query = f10Input.value
    const list = root.querySelector<HTMLElement>('[data-testid="ingame-settings-list"]')
    if (list) {
      list.innerHTML = renderF10ListHtml()
      bindF10List(list)
    }
  })
  root.querySelectorAll<HTMLButtonElement>('[data-f10-filter]').forEach(btn => {
    btn.addEventListener('click', () => { f10Filter = btn.dataset.f10Filter!; notify() })
  })
  bindF10List(root)

  // Pro Switches bindings
  const swSearch = root.querySelector<HTMLInputElement>('[data-sw-search]')
  swSearch?.addEventListener('input', () => {
    state.switchQuery = swSearch.value
    const list = root.querySelector<HTMLElement>('[data-testid="switches-list"]')
    if (list) {
      list.innerHTML = renderSwitchesListHtml()
      bindSwitchList(list)
    }
  })
  root.querySelector('[data-sw-changed]')?.addEventListener('click', () => {
    state.switchChangedOnly = !state.switchChangedOnly
    notify()
  })
  root.querySelector('[data-sw-dev]')?.addEventListener('click', () => {
    state.switchShowDev = !state.switchShowDev
    notify()
  })
  root.querySelectorAll<HTMLButtonElement>('[data-sw-group]').forEach(btn => {
    btn.addEventListener('click', () => {
      state.switchGroup = btn.dataset.swGroup!
      notify()
    })
  })

  bindSwitchList(root)
}
