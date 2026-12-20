import type { Status } from './macos'
import type { PlayFrames } from './macos-frame-data'
import { importRun, keepRun, pasteLimit, readRuns, storageKey, summarizeRun, type Run } from './macos-history-data'
import { caption, caution, rows, stamp } from './macos-history-view'
import './macos-history.css'

const el = (name: string) => document.getElementById(name)!
const button = (name: string) => el(name) as HTMLButtonElement

export function setupRunHistory() {
  const dialog = el('run-dialog') as HTMLDialogElement
  const a = el('run-a') as HTMLSelectElement
  const b = el('run-b') as HTMLSelectElement
  const transfer = el('run-transfer')
  const text = el('run-text') as HTMLTextAreaElement
  const message = el('run-message')
  const confirm = el('run-confirm')
  let enabled = false
  let entries: Run[] = []
  let pasted: Run | undefined
  let pending: number[] = []

  function summary() {
    el('history-caption').textContent = entries[0] ? 'Last run · ' + caption(entries[0]) : 'Compare runs and review FPS'
  }

  function load() {
    try {
      if (el('run-storage').hidden) entries = readRuns(localStorage.getItem(storageKey))
    } catch { el('run-storage').hidden = false }
    summary()
  }

  function save(next: Run[]) {
    entries = next
    try {
      if (entries.length) localStorage.setItem(storageKey, JSON.stringify(entries))
      else localStorage.removeItem(storageKey)
      el('run-storage').hidden = true
    } catch { el('run-storage').hidden = false }
    summary()
  }

  const local = (field: HTMLSelectElement) => entries.find(r => String(r.at) === field.value)
  const option = (r: Run) => new Option(stamp(r) + ' · ' + caption(r), String(r.at))

  function hideTools() {
    pending = []
    message.textContent = text.value = ''
    transfer.hidden = confirm.hidden = true
    button('run-paste').setAttribute('aria-expanded', 'false')
    button('run-copy').setAttribute('aria-expanded', 'false')
  }

  function compare() {
    hideTools()
    const left = local(a)
    const right = b.value === 'pasted' ? pasted : local(b)
    const empty = !left && !right
    el('run-empty').hidden = !empty
    el('run-table').hidden = empty
    el('run-hint').textContent = caution(left, right)
    button('run-forget').disabled = button('run-copy').disabled = !left
    button('run-clear').disabled = !entries.length
    const body = el('run-rows')
    body.replaceChildren()
    for (const [label, read] of rows) {
      const row = document.createElement('tr')
      const name = document.createElement('th')
      name.scope = 'row'
      name.textContent = label
      row.append(name)
      const x = left ? read(left) : '—'
      const y = right ? read(right) : '—'
      row.insertCell().textContent = x
      row.insertCell().textContent = y
      row.toggleAttribute('data-different', !!left && !!right && x !== y)
      body.append(row)
    }
    el('run-table').scrollTop = 0
  }

  function pickB(preferred?: string) {
    b.replaceChildren(new Option('Choose a second run', ''), ...entries.filter(r => String(r.at) !== a.value).map(option))
    if (pasted) b.append(new Option('Pasted · ' + stamp(pasted) + ' · ' + caption(pasted), 'pasted'))
    if (preferred && [...b.options].some(row => row.value === preferred)) b.value = preferred
    else b.selectedIndex = b.options.length > 1 ? 1 : 0
    b.disabled = b.options.length === 1
    compare()
  }

  function refresh() {
    a.replaceChildren(...(entries.length ? entries.map(option) : [new Option('No local sessions', '')]))
    a.disabled = !entries.length
    pickB()
  }

  function open() {
    if (!enabled) return
    load()
    refresh()
    dialog.showModal()
    button('run-close').focus()
  }

  a.onchange = () => pickB(b.value)
  b.onchange = compare
  button('home-history').onclick = button('console-history').onclick = open
  button('run-close').onclick = () => dialog.close()
  dialog.onclose = () => {
    pasted = undefined
    refresh()
  }

  text.maxLength = pasteLimit + 1
  function share(run?: Run) {
    hideTools()
    transfer.hidden = false
    button(run ? 'run-copy' : 'run-paste').setAttribute('aria-expanded', 'true')
    text.readOnly = !!run
    text.value = run ? JSON.stringify(run) : ''
    button('run-read').textContent = run ? 'Copy' : 'Compare'
    el('run-share').textContent = run
      ? 'Review before copying. Includes chip, system and build details, launch time, graphics settings and measurements. Excludes names, paths and logs.'
      : 'Paste a Play summary from another Mac. It stays here until you close this window.'
    text.focus()
    if (run) { text.select(); text.scrollTop = 0 }
  }
  button('run-copy').onclick = () => share(local(a))
  button('run-paste').onclick = () => share()
  button('run-cancel').onclick = () => {
    hideTools()
    button(text.readOnly ? 'run-copy' : 'run-paste').focus()
  }
  button('run-read').onclick = async () => {
    if (text.readOnly) {
      const current = text.value
      try {
        await navigator.clipboard.writeText(current)
        if (text.value !== current || !text.readOnly) return
        hideTools()
        message.textContent = 'Copied Run A.'
        button('run-copy').focus()
      } catch {
        if (text.value !== current || !text.readOnly) return
        text.focus()
        text.select()
        message.textContent = 'Press ⌘C to copy.'
      }
      return
    }
    const run = importRun(text.value)
    if (!run) {
      message.textContent = 'Paste a valid Play summary.'
      text.focus()
      return
    }
    pasted = run
    pickB('pasted')
    b.focus()
  }

  function ask(clear: boolean) {
    hideTools()
    const selected = local(a)
    if (!selected) return
    pending = clear ? entries.map(r => r.at) : [selected.at]
    el('run-question').textContent = (clear ? 'Clear all local summaries?' : 'Forget ' + stamp(selected) + '?') + ' Logs will stay on disk.'
    confirm.hidden = false
    button('run-keep').focus()
  }
  button('run-forget').onclick = () => ask(false)
  button('run-clear').onclick = () => ask(true)
  button('run-keep').onclick = () => { hideTools(); a.focus() }
  button('run-remove').onclick = () => {
    if (!pending.length) return
    load()
    save(entries.filter(r => !pending.includes(r.at)))
    refresh()
    if (entries.length) a.focus()
    else button('run-close').focus()
  }

  window.addEventListener('storage', event => {
    if (!enabled || (event.key !== null && event.key !== storageKey)) return
    load()
    if (dialog.open) refresh()
  })

  return {
    get open() { return dialog.open },
    enable(on: boolean) {
      if (enabled === on) return
      enabled = on
      el('home-history').hidden = el('console-history').hidden = el('fps-monitor').hidden = !on
      if (on) load()
      else { entries = []; dialog.close(); summary() }
    },
    record(status: Status, frames: PlayFrames) {
      if (!enabled) return
      const run = summarizeRun(status, frames)
      if (!run) return
      load()
      const next = keepRun(entries, run)
      if (next === entries) return
      save(next)
      if (dialog.open) refresh()
    },
  }
}
