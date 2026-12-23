import { Drift, channels, legacyFilter, preview, readFace, rounded, type Filter, type Sample, type Setting } from './controller-filter'

export type Tuning = Setting & { vibration: number | null }
export type Settings = {
  read(): Tuning & { deadzone: boolean }
  save(draft: Tuning): Promise<void>
}

const el = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T
const input = (name: string) => el<HTMLInputElement>('tune-' + name)
const button = (name: string) => el<HTMLButtonElement>(name)

// Drafts stay in this dialog. Only the percentages, curve and button
// selection leave the viewer, and only when the user chooses Save.
export function setupTuning(settings: Settings, finish: () => void) {
  const panel = el<HTMLFieldSetElement>('tune-panel')
  const save = button('tune-save')
  const cancel = button('pads-close')
  const measure = button('tune-measure')
  const note = el('tune-note')
  const progress = el<HTMLProgressElement>('tune-progress')
  const face = el<HTMLSelectElement>('tune-face')
  const custom = input('custom')
  const raw = input('raw')
  let standard = legacyFilter('0')
  let key = ''
  let active = false
  let saving = false
  let measurement: { key: string; drift: Drift } | undefined

  function sync() {
    measure.disabled = !key && !measurement
    measure.textContent = measurement ? 'Stop' : 'Measure drift'
    save.disabled = saving || !!measurement
    cancel.disabled = saving
    panel.disabled = saving
    progress.hidden = !measurement
    for (const id of [...channels, 'smooth']) input(id).disabled = !custom.checked
    for (const id of [...channels, 'vibration']) {
      const percent = input(id).value + '%'
      el('tune-' + id + '-value').textContent = percent
      input(id).setAttribute('aria-valuetext', percent)
    }
  }

  function setRadii(filter: Filter) {
    for (const id of channels) input(id).valueAsNumber = filter[id]
    input('smooth').checked = filter.smooth
  }

  function read(): Tuning {
    const tune = custom.checked ? {
      left: input('left').valueAsNumber,
      right: input('right').valueAsNumber,
      trigger: input('trigger').valueAsNumber,
      smooth: input('smooth').checked,
    } : null
    const level = input('vibration').valueAsNumber
    return { tune, face: readFace(face.value), vibration: level === 100 ? null : level }
  }

  function load(value: Tuning) {
    raw.checked = false
    custom.checked = !!value.tune
    setRadii(value.tune ?? rounded(standard))
    face.value = value.face
    input('vibration').valueAsNumber = value.vibration ?? 100
    sync()
  }

  function show(edit: boolean) {
    active = edit
    measurement = undefined
    key = ''
    el('pads-dialog').classList.toggle('tuning', edit)
    el('pads-title').textContent = edit ? 'Controller tuning' : 'Controller test'
    for (const id of ['pads-feedback', 'pads-vibrate', 'pads-tune']) el(id).hidden = edit
    panel.hidden = save.hidden = note.hidden = !edit
    cancel.classList.toggle('suggested', !edit)
    cancel.textContent = edit ? 'Cancel' : 'Done'
    if (edit) {
      const value = settings.read()
      standard = legacyFilter(value.deadzone ? '1' : '0')
      load(value)
      note.textContent = 'Preview changes here. Save applies them to all controllers on the next Play.'
    }
  }

  function stop(message: string) {
    measurement = undefined
    note.textContent = message
    sync()
  }

  measure.addEventListener('click', () => {
    if (measurement) return stop('Measurement stopped. Settings are unchanged.')
    if (!key || saving || document.hidden || !document.hasFocus()) return
    measurement = { key, drift: new Drift(performance.now()) }
    progress.value = 0
    note.textContent = 'Release all controls and let the sticks rest for a few seconds.'
    sync()
  })

  button('tune-reset').addEventListener('click', () => {
    load({ tune: null, face: 'off', vibration: null })
    stop('Previewing the standard filter setting, original buttons and full vibration.')
  })
  panel.addEventListener('input', event => {
    if (event.target === custom && !custom.checked) setRadii(rounded(standard))
    stop('Changes are in the preview. Choose Save to use them on the next Play.')
  })

  save.addEventListener('click', async () => {
    if (!active || saving || measurement) return
    saving = true
    note.textContent = 'Saving…'
    sync()
    try {
      await settings.save(read())
    } catch (error) {
      note.textContent = 'Could not save. ' + String(error)
      return
    } finally {
      saving = false
      sync()
    }
    finish()
  })

  function sample(input: Sample | null, next: string) {
    if (!active) return input
    if (key !== next) {
      key = next
      sync()
    }
    if (measurement) {
      const result = measurement.drift.read(performance.now(), key === measurement.key ? input : null)
      switch (result.status) {
        case 'interrupted':
          stop('Measurement interrupted. Check the controller and try again.')
          break
        case 'moving':
          stop('Input detected. Release all buttons, sticks and triggers and try again.')
          break
        case 'measuring':
          progress.value = result.percent
          break
        case 'done':
          custom.checked = true
          raw.checked = false
          setRadii({ ...result.result, smooth: el<HTMLInputElement>('tune-smooth').checked })
          stop('Suggested dead zones include a 2% margin. Try moving the sticks before saving.')
      }
    }
    if (raw.checked || !input) return input
    const draft = read()
    return preview(input, draft.tune ?? standard, draft.face)
  }

  return { show, sample, saving: () => saving, active: () => active, raw: () => raw.checked }
}
