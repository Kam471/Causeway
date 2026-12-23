// Causeway 3.0.0 V3 — Controller view (DualSense Live Deck + Tester + Input & Prompts)

import {
  DUALSENSE_PRESETS,
  activePresetId,
  dsSwitchBool,
  dsSwitchInt,
  filterPresetOps,
  padConnectionBadge,
} from '../dualsense-deck'
import { openControllerTest } from '../controller-test'
import { faceKey, readFace, readTune, tuneKey } from '../controller-filter'
import { inputChanges, inputMode, promptChanges, promptMode } from '../input-guide'
import type { SwitchView } from '../types'
import { applyOps, state } from './state'
import { esc, toast, unq } from './utils'

function swOf(name: string): SwitchView | undefined {
  return state.snap?.switches.find(s => s.name === name)
}

function effStr(name: string, fallback = ''): string {
  const s = swOf(name)
  if (!s || !s.eff.on) return fallback
  return unq(s.eff.val)
}

export function renderController(): string {
  const switches = state.snap?.switches ?? []
  const badge = padConnectionBadge(state.pad)
  const activePreset = activePresetId(switches)

  const btBufferMs = dsSwitchInt(switches, 'LARP_DS_BT_BUFFER_MS', 64)
  const idleMins = dsSwitchInt(switches, 'LARP_DS_IDLE_MINUTES', 0)
  const hapticsGain = dsSwitchInt(switches, 'LARP_HAPTICS_GAIN', 0)
  const btHaptics = dsSwitchBool(switches, 'LARP_DS_BT_HAPTICS', true)
  const rumbleSynth = dsSwitchBool(switches, 'LARP_DS_RUMBLE_SYNTH', false)
  const triggerRumble = dsSwitchBool(switches, 'LARP_DS_TRIGGER_RUMBLE', true)
  const lightbar = effStr('LARP_DS_LIGHTBAR', 'dynamic') || 'dynamic'

  const kbOn = swOf('LARP_KEYBOARD')?.eff.on ?? false
  const controlsVal = effStr('LARP_CONTROLS', '')
  const curInput = inputMode(kbOn, controlsVal)
  const curPrompts = promptMode(
    effStr('LARP_PROMPTS', ''),
    swOf('LARP_KEY_PROMPTS')?.eff.on ?? false,
    kbOn,
  )

  const lightbarOptions = ['dynamic', 'blue', 'red', 'amber', 'magenta', 'white', 'off']
  const idleOptions = [
    { val: 0, label: 'Never' },
    { val: 10, label: '10 min' },
    { val: 15, label: '15 min' },
    { val: 30, label: '30 min' },
  ]

  return `
    <div class="v3-page" data-testid="page-controller">
      <div class="v3-page-head">
        <div>
          <h1 class="v3-page-title">Controller & DualSense</h1>
          <p class="v3-page-sub">Live connection telemetry, haptics tuning, stick calibration and prompt layout</p>
        </div>
        <button type="button" class="v3-btn primary" data-action="open-tester" data-testid="open-controller-tester">
          Test sticks & buttons
        </button>
      </div>

      <section class="v3-surface" data-testid="dualsense-live-deck">
        <div class="v3-between" style="margin-bottom:14px">
          <div>
            <div class="v3-row-title" style="font-size:15px">DualSense Live Deck</div>
            <div class="v3-row-desc">${esc(badge.batteryText !== '—' ? `Battery ${badge.batteryText} · ${badge.rateText}` : 'Connect a DualSense over USB or Bluetooth for live battery and haptics status')}</div>
          </div>
          <span class="v3-pill ${badge.tone === 'warn' ? 'warn' : badge.tone === 'ok' ? 'ok' : badge.tone === 'info' ? 'accent' : ''}">
            <span class="v3-dot ${badge.tone === 'ok' ? 'ok' : badge.tone === 'warn' ? 'warn' : badge.tone === 'info' ? 'accent' : ''}"></span>
            ${esc(badge.label)}
          </span>
        </div>

        <div class="v3-grid-4">
          ${DUALSENSE_PRESETS.map(p => `
            <button
              type="button"
              class="v3-preset-card${activePreset === p.id ? ' active' : ''}"
              data-ds-preset="${esc(p.id)}"
              data-testid="ds-preset-${esc(p.id)}"
            >
              <div class="v3-preset-card-title">${esc(p.label)}</div>
              <div class="v3-preset-card-sub">${esc(p.tagline)}</div>
            </button>
          `).join('')}
        </div>
      </section>

      <section>
        <div class="v3-group-label">DualSense Haptics & Wireless</div>
        <div class="v3-list">
          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">Bluetooth haptics buffer</div>
              <div class="v3-row-desc">Lower latency on clean BT links (64 ms default); raise if wireless haptics crackle</div>
            </div>
            <div class="v3-row-ctrl">
              <span class="v3-num v3-muted" style="min-width:44px;text-align:right">${btBufferMs} ms</span>
              <input type="range" class="v3-range" min="32" max="255" step="8" value="${btBufferMs}" data-ds-range="LARP_DS_BT_BUFFER_MS" aria-label="Bluetooth haptics buffer ms">
            </div>
          </div>

          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">Haptics gain</div>
              <div class="v3-row-desc">Boost or soften DualSense actuator intensity (-12 to +6 dB)</div>
            </div>
            <div class="v3-row-ctrl">
              <span class="v3-num v3-muted" style="min-width:44px;text-align:right">${hapticsGain > 0 ? `+${hapticsGain}` : hapticsGain} dB</span>
              <input type="range" class="v3-range" min="-12" max="6" step="1" value="${hapticsGain}" data-ds-range="LARP_HAPTICS_GAIN" aria-label="Haptics gain dB">
            </div>
          </div>

          ${renderDsToggle('Bluetooth haptics', 'Stream synthesized DualSense haptics over wireless Bluetooth', 'LARP_DS_BT_HAPTICS', btHaptics)}
          ${renderDsToggle('Ducked rumble synthesis', 'Synthesize low-frequency vibration during quiet scenes on USB & BT', 'LARP_DS_RUMBLE_SYNTH', rumbleSynth)}
          ${renderDsToggle('Adaptive trigger rumble', 'Feed trigger vibration and resistance cues to L2 / R2', 'LARP_DS_TRIGGER_RUMBLE', triggerRumble)}

          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">Lightbar colour</div>
              <div class="v3-row-desc">Dynamic follows in-game state; low-battery pulse triggers below 15%</div>
            </div>
            <div class="v3-row-ctrl">
              <select class="v3-select" data-ds-select="LARP_DS_LIGHTBAR" aria-label="Lightbar colour">
                ${lightbarOptions.map(o => `<option value="${o}" ${lightbar === o ? 'selected' : ''}>${o[0].toUpperCase() + o.slice(1)}</option>`).join('')}
              </select>
            </div>
          </div>

          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">Wireless idle power-off</div>
              <div class="v3-row-desc">Automatically power down Bluetooth DualSense when idle</div>
            </div>
            <div class="v3-row-ctrl">
              <select class="v3-select" data-ds-idle aria-label="Wireless idle timeout">
                ${idleOptions.map(o => `<option value="${o.val}" ${idleMins === o.val ? 'selected' : ''}>${o.label}</option>`).join('')}
              </select>
            </div>
          </div>
        </div>
      </section>

      <section>
        <div class="v3-group-label">Input & Prompts</div>
        <div class="v3-list">
          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">Input mode</div>
              <div class="v3-row-desc">Choose automatic switching, gamepad focus, or keyboard & mouse</div>
            </div>
            <div class="v3-row-ctrl">
              <div class="v3-seg">
                ${[
                  { id: 'auto', label: 'Auto' },
                  { id: 'pad', label: 'Controller' },
                  { id: 'kbm', label: 'Keyboard & Mouse' },
                ].map(m => `<button type="button" class="v3-seg-btn${curInput === m.id ? ' active' : ''}" data-input-mode="${m.id}">${m.label}</button>`).join('')}
              </div>
            </div>
          </div>

          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">On-screen button prompts</div>
              <div class="v3-row-desc">Display PlayStation, Xbox, keyboard, or live-switching icons</div>
            </div>
            <div class="v3-row-ctrl">
              <select class="v3-select" data-prompt-mode aria-label="Button prompts">
                ${[
                  { id: 'auto', label: 'Auto' },
                  { id: 'playstation', label: 'PlayStation (DualSense)' },
                  { id: 'xbox', label: 'Xbox' },
                  { id: 'keyboard', label: 'Keyboard & Mouse' },
                  { id: 'live', label: 'Follow last input' },
                ].map(p => `<option value="${p.id}" ${curPrompts === p.id ? 'selected' : ''}>${p.label}</option>`).join('')}
              </select>
            </div>
          </div>
        </div>
      </section>
    </div>
  `
}

function renderDsToggle(title: string, desc: string, name: string, checked: boolean): string {
  const exists = !!swOf(name)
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
          data-ds-toggle="${esc(name)}"
          ${exists ? '' : 'disabled'}
        >
          <span class="v3-toggle-state">${checked ? 'On' : 'Off'}</span>
          <span class="v3-toggle-track"><span class="v3-toggle-thumb"></span></span>
        </button>
      </div>
    </div>
  `
}

export function bindController(root: HTMLElement): void {
  root.querySelectorAll<HTMLButtonElement>('[data-ds-preset]').forEach(btn => {
    btn.addEventListener('click', () => {
      const preset = DUALSENSE_PRESETS.find(p => p.id === btn.dataset.dsPreset)
      if (!preset || !state.snap) return
      const ops = filterPresetOps(preset, state.snap.switches)
      if (ops.length) void applyOps(ops, `Applied DualSense preset: ${preset.label}`)
      else toast(`${preset.label} switches not present in current script`, 'warn')
    })
  })

  root.querySelectorAll<HTMLInputElement>('[data-ds-range]').forEach(inp => {
    inp.addEventListener('change', () => {
      const name = inp.dataset.dsRange!
      void applyOps([{ name, on: true, val: `"${inp.value}"` }])
    })
  })

  root.querySelectorAll<HTMLButtonElement>('[data-ds-toggle]').forEach(btn => {
    btn.addEventListener('click', () => {
      const name = btn.dataset.dsToggle!
      const next = btn.getAttribute('aria-checked') !== 'true'
      void applyOps([{ name, on: true, val: next ? '"1"' : '"0"' }])
    })
  })

  root.querySelector<HTMLSelectElement>('[data-ds-select]')?.addEventListener('change', e => {
    const sel = e.currentTarget as HTMLSelectElement
    void applyOps([{ name: sel.dataset.dsSelect!, on: true, val: `"${sel.value}"` }])
  })

  root.querySelector<HTMLSelectElement>('[data-ds-idle]')?.addEventListener('change', e => {
    const mins = Number((e.currentTarget as HTMLSelectElement).value)
    void applyOps([mins > 0 ? { name: 'LARP_DS_IDLE_MINUTES', on: true, val: `"${mins}"` } : { name: 'LARP_DS_IDLE_MINUTES', on: false }])
  })

  root.querySelectorAll<HTMLButtonElement>('[data-input-mode]').forEach(btn => {
    btn.addEventListener('click', () => {
      const ops = inputChanges(btn.dataset.inputMode!, !!swOf('LARP_CONTROLS'))
      if (ops.length) void applyOps(ops, 'Input mode updated')
    })
  })

  root.querySelector<HTMLSelectElement>('[data-prompt-mode]')?.addEventListener('change', e => {
    const val = (e.currentTarget as HTMLSelectElement).value
    const ops = promptChanges(val, !!swOf('LARP_KEY_PROMPTS'))
    if (ops.length) void applyOps(ops, 'Button prompts updated')
  })

  root.querySelector('[data-action="open-tester"]')?.addEventListener('click', () => {
    const tuneSw = swOf(tuneKey)
    const faceSw = swOf(faceKey)
    const legacy = effStr('LARP_STICK_DEADZONE', '')
    openControllerTest({
      host: document.body,
      initial: {
        tune: tuneSw?.eff.on ? readTune(unq(tuneSw.eff.val)) : null,
        face: faceSw?.eff.on ? readFace(unq(faceSw.eff.val)) : 'off',
      },
      legacy,
      canTune: !!tuneSw,
      canSwap: !!faceSw,
      running: () => state.running,
      save: async ops => applyOps(ops, 'Controller calibration saved'),
      closed: () => {},
    })
  })
}
