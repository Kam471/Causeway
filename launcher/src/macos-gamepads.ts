import { invoke } from '@tauri-apps/api/core'
import { setupTuning, type Settings } from './macos-tune'
import type { Sample } from './controller-filter'
import './macos-gamepads.css'

type Pad = { haptics: boolean; revision: number; buttons: number; triggers: [number, number]; axes: [number, number, number, number] }
type Snapshot = (Pad | null)[] | null

const control = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById('pads-' + id) as T

function signal(label: string, bit: number) {
  const mark = document.createElement('span')
  mark.className = 'pad-signal'
  mark.textContent = label
  mark.dataset.padBit = String(bit)
  return mark
}

// Match the Windows guest's XInput conversion, including negative
// stick travel. Move ABXY to the low bits for the shared filter and
// retain every other button for the drift test.
function sample(pad: Pad): Sample {
  const [x, y, z, w] = pad.axes.map(value => Math.max(-1, Math.fround(value / 32767)))
  return {
    left: [x, y], right: [z, w],
    triggers: [Math.fround(pad.triggers[0] / 255), Math.fround(pad.triggers[1] / 255)],
    buttons: (pad.buttons >>> 12) | ((pad.buttons & 4095) << 4),
  }
}

function side(index: number) {
  const name = index === 0 ? 'Left' : 'Right'
  const trigger = document.createElement('div')
  const level = document.createElement('progress')
  level.max = 255
  const value = document.createElement('span')
  const caption = document.createElement('div')
  caption.append(name + ' trigger', value)
  trigger.append(caption, level)
  control('triggers').append(trigger)
  const stick = document.createElement('div')
  const disk = document.createElement('div')
  disk.className = 'pad-disk'
  const dot = document.createElement('b')
  disk.append(dot)
  const data = document.createElement('div')
  const position = document.createElement('span')
  data.append(name + ' stick', position)
  stick.append(disk, data)
  control('sticks').append(stick)
  return (pad: Sample | null) => {
    const [x, y] = (index === 0 ? pad?.left : pad?.right) ?? [0, 0]
    const scale = 42 / Math.max(1, Math.hypot(x, y))
    dot.style.left = (50 + x * scale) + '%'
    dot.style.top = (50 - y * scale) + '%'
    position.textContent = x.toFixed(2) + '  ' + y.toFixed(2)
    level.value = (pad?.triggers[index] ?? 0) * 255
    value.textContent = Math.round(level.value * 100 / 255) + '%'
    return name + ' trigger ' + value.textContent + ', stick ' + position.textContent
  }
}

export function setupGamepads(settings: Settings) {
  const tuning = setupTuning(settings, finish)
  const dialog = control<HTMLDialogElement>('dialog')
  const list = control<HTMLSelectElement>('list')
  const status = control('status')
  const reading = control('reading')
  const face = control('face')
  const vibrate = control<HTMLButtonElement>('vibrate')
  const feedback = control('feedback')
  const sides = [side(0), side(1)]
  control('directions').append(signal('↑', 1), signal('←', 4), signal('→', 8), signal('↓', 2))
  control('middle').append(signal('LB', 256), signal('RB', 512), signal('View', 32),
    signal('Menu', 16), signal('L3', 64), signal('R3', 128))
  control('buttons').append(signal('Y', 32768), signal('X', 16384), signal('B', 8192), signal('A', 4096))
  const signals = Array.from(face.querySelectorAll<HTMLElement>('[data-pad-bit]'))
  let serial = 0
  let timer: number | undefined
  let last: Snapshot = null
  let selected = ''
  let pending = false
  let ready = 0
  let response: { key: string; text: string } | null = null

  function selection(pad?: Pad | null) {
    return pad?.haptics ? list.value + '/' + pad.revision : ''
  }

  function showFeedback(pad?: Pad | null) {
    const key = selection(pad)
    if (response?.key !== key) response = null
    vibrate.disabled = !key || pending || performance.now() < ready
    list.disabled = pending
    control<HTMLButtonElement>('tune').disabled = pending
    const note = response?.text ?? (key ? 'Try one short, light pulse.' : pad ? 'Vibration unavailable.' : 'No input is recorded.')
    if (feedback.textContent !== note) feedback.textContent = note
  }

  function present(snapshot: Snapshot, message?: string) {
    last = snapshot
    const slots = (snapshot ?? []).flatMap((pad, i) => pad ? [String(i)] : [])
    if (slots.join() !== Array.from(list.options, item => item.value).join()) {
      list.replaceChildren(...slots.map(slot => new Option('Controller ' + (Number(slot) + 1), slot)))
      if (slots.includes(selected)) list.value = selected
    }
    if (slots.length) selected = list.value
    list.hidden = !slots.length
    const pad = list.value ? snapshot?.[Number(list.value)] : null
    showFeedback(pad)
    face.dataset.active = String(!!pad)
    const displayed = tuning.sample(pad ? sample(pad) : null, pad ? list.value + '/' + pad.revision : '')
    const bits = displayed ? ((displayed.buttons & 15) << 12) | (displayed.buttons >>> 4) : 0
    const buttons: string[] = []
    for (const mark of signals) {
      const down = !!(bits & Number(mark.dataset.padBit))
      mark.classList.toggle('pressed', down)
      if (down) buttons.push(mark.textContent ?? '')
    }
    const positions = sides.map(draw => draw(displayed))
    const note = message ?? (pad ? tuning.active()
      ? tuning.raw() ? 'Showing raw controller input.' : 'Previewing your stick, trigger and button settings.'
      : 'Move the sticks and try each button. Labels follow the guest layout.'
      : snapshot ? 'Connect an extended gamepad in macOS. This test checks again automatically.'
        : 'Paused. Return to this window to continue.')
    if (status.textContent !== note) status.textContent = note
    reading.textContent = pad ? buttons.length ? 'Pressed ' + buttons.join('  ·  ') : 'No buttons pressed' : ''
    reading.setAttribute('aria-label', pad ? [reading.textContent, ...positions].join('. ') : '')
  }

  vibrate.addEventListener('click', async () => {
    const pad = last?.[Number(list.value)]
    if (!dialog.open || tuning.active() || document.hidden || !document.hasFocus() || !pad?.haptics || vibrate.disabled) return
    const token = serial
    const key = selection(pad)
    pending = true
    ready = performance.now() + 1050
    response = { key, text: 'Sending pulse…' }
    showFeedback(pad)
    try {
      const sent = await invoke<boolean>('mac_test_vibration', { slot: Number(list.value), revision: pad.revision })
      if (token === serial) response = { key, text: sent ? 'Pulse sent.' : 'Pulse skipped. Try again.' }
    } catch {
      if (token === serial) response = { key, text: 'Could not send a pulse.' }
    } finally {
      pending = false
      if (dialog.open) showFeedback(last?.[Number(list.value)])
    }
  })

  function stop() {
    serial++
    window.clearTimeout(timer)
    if (last || pending) void invoke('mac_gamepads_end').catch(() => {})
    present(null)
  }

  async function poll(token: number) {
    if (token !== serial || !dialog.open || document.hidden || !document.hasFocus()) return
    let delay = 500
    try {
      const next = await invoke<Snapshot>('mac_gamepads')
      if (token !== serial || !dialog.open) return
      present(next)
      if (next?.some(Boolean)) delay = 33
    } catch {
      if (token !== serial || !dialog.open) return
      present(null, 'Could not read gamepads. Retrying…')
    }
    timer = window.setTimeout(() => void poll(token), delay)
  }

  function restart() {
    if (!dialog.open) return
    stop()
    if (!document.hidden && document.hasFocus()) {
      present(null, 'Looking for gamepads…')
      void poll(serial)
    }
  }

  list.addEventListener('change', () => present(last))
  function finish() {
    if (tuning.saving()) return
    stop()
    selected = ''
    dialog.close()
  }

  // The close event is queued. Revoke pending pulses synchronously on
  // Escape and Done, before a new dialog can open in the same turn.
  dialog.addEventListener('cancel', event => {
    event.preventDefault()
    finish()
  })
  dialog.addEventListener('close', () => {
    if (!dialog.open && last) {
      stop()
      selected = ''
    }
  })
  window.addEventListener('blur', () => { if (dialog.open) stop() })
  window.addEventListener('focus', restart)
  document.addEventListener('visibilitychange', restart)
  control('close').addEventListener('click', finish)
  control('tune').addEventListener('click', () => {
    tuning.show(true)
    present(last)
    document.getElementById('tune-custom')?.focus()
  })
  for (const id of ['open', 'settings']) {
    control(id).addEventListener('click', () => {
      tuning.show(id === 'settings')
      dialog.showModal()
      restart()
    })
  }
  return dialog
}
