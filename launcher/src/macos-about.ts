import { invoke } from '@tauri-apps/api/core'

export type ChecklistLocation = { selection: string; path: string | null; problem: string | null }
export type ChecklistStep = { key: string; label: string; done: boolean }
export type AboutOverview = {
  version: string
  architecture: string
  hardware: { report: string; limits: { cardMib: number; streamMib: number; workers: number } | null }
  locations: ChecklistLocation[]
}

const STEPS: [string, string][] = [
  ['game', 'Choose the game folder'],
  ['package', 'Choose the Causeway folder'],
  ['wine', 'Choose Wine or CrossOver'],
  ['prefix', 'Choose or create a Wine prefix'],
]
const DISMISS_KEY = 'causeway.macChecklistDismissed'

export function checklistSteps(locations: ChecklistLocation[]): ChecklistStep[] {
  return STEPS.map(([key, label]) => {
    const row = locations.find(item => item.selection === key)
    return { key, label, done: !!row?.path && !row.problem }
  })
}

export function checklistSummary(steps: ChecklistStep[]): string {
  const done = steps.filter(step => step.done).length
  return done === steps.length ? `All ${steps.length} steps ready` : `${done} of ${steps.length} steps ready`
}

function readDismissed(): boolean {
  try { return localStorage.getItem(DISMISS_KEY) === '1' } catch { return false }
}

function writeDismissed(hidden: boolean) {
  try {
    if (hidden) localStorage.setItem(DISMISS_KEY, '1')
    else localStorage.removeItem(DISMISS_KEY)
  } catch { /* The choice still applies until the window reloads. */ }
}

function legacyCopy(text: string): boolean {
  const area = document.createElement('textarea')
  area.value = text
  area.setAttribute('readonly', '')
  area.setAttribute('aria-hidden', 'true')
  area.style.position = 'fixed'
  area.style.opacity = '0'
  document.body.append(area)
  area.select()
  let ok = false
  try { ok = document.execCommand('copy') } catch { ok = false }
  area.remove()
  return ok
}

function copyText(text: string): Promise<boolean> {
  return new Promise(resolve => {
    const failed = () => resolve(legacyCopy(text))
    if (navigator.clipboard?.writeText) navigator.clipboard.writeText(text).then(() => resolve(true), failed)
    else failed()
  })
}

export function setupAbout(openSetup: () => void) {
  const el = (id: string) => document.getElementById(id)!
  const dialog = el('about-dialog') as HTMLDialogElement
  const checklist = el('setup-checklist')
  const steps = el('checklist-steps')
  const progress = el('checklist-progress')
  const reportStatus = el('about-report-status')
  const copy = el('about-copy') as HTMLButtonElement
  const save = el('about-save') as HTMLButtonElement
  let dismissed = readDismissed()
  let locations: ChecklistLocation[] = []
  let busy = false

  function renderChecklist() {
    checklist.hidden = dismissed
    if (dismissed) return
    const rows = checklistSteps(locations)
    progress.textContent = checklistSummary(rows)
    steps.replaceChildren(...rows.map(step => {
      const row = document.createElement('div')
      row.className = 'row checklist-step'
      row.dataset.step = step.key
      row.dataset.done = String(step.done)
      const icon = document.createElement('i')
      if (step.done) {
        icon.className = 'valid'
        icon.innerHTML = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m3.5 8.4 3 3 6-6.4"/></svg>'
      }
      const detail = document.createElement('div')
      detail.className = 'detail'
      const label = document.createElement('strong')
      label.textContent = step.label
      const note = document.createElement('p')
      note.textContent = step.done ? 'Ready' : 'Not set up yet'
      detail.append(label, note)
      row.append(icon, detail)
      if (!step.done) {
        const button = document.createElement('button')
        button.className = 'plain'
        button.dataset.openSetup = step.key
        button.textContent = 'Open Mac setup'
        button.setAttribute('aria-label', 'Open Mac setup for ' + step.label)
        row.append(button)
      }
      return row
    }))
  }

  function setBusy(next: boolean) {
    busy = next
    copy.disabled = save.disabled = busy
  }

  async function runReport(kind: 'copy' | 'save') {
    if (busy) return
    setBusy(true)
    reportStatus.textContent = kind === 'copy' ? 'Making the support report…' : 'Opening the save dialog…'
    try {
      if (kind === 'copy') {
        const report = await invoke<string>('mac_support_report')
        const ok = await copyText(report)
        reportStatus.textContent = ok ? 'Copied support report.' : 'Could not copy. Use Save report instead.'
      } else {
        const saved = await invoke<boolean>('mac_support_save')
        reportStatus.textContent = saved ? 'Saved support report.' : 'Save cancelled.'
      }
    } catch {
      reportStatus.textContent = 'Could not prepare the support report. Try again.'
    } finally {
      setBusy(false)
    }
  }

  el('about-open').addEventListener('click', () => {
    reportStatus.textContent = ''
    dialog.showModal()
  })
  el('about-close').addEventListener('click', () => dialog.close())
  copy.addEventListener('click', () => { void runReport('copy') })
  save.addEventListener('click', () => { void runReport('save') })
  el('checklist-dismiss').addEventListener('click', () => {
    dismissed = true
    writeDismissed(true)
    renderChecklist()
  })
  el('checklist-open').addEventListener('click', openSetup)
  el('about-show-checklist').addEventListener('click', () => {
    dismissed = false
    writeDismissed(false)
    renderChecklist()
    dialog.close()
    reportStatus.textContent = ''
  })
  steps.addEventListener('click', event => {
    if ((event.target as Element).closest('[data-open-setup]')) openSetup()
  })

  return {
    update(snapshot: AboutOverview) {
      locations = snapshot.locations
      el('about-version').textContent = `Causeway ${snapshot.version} · ${snapshot.architecture}`
      const { report, limits } = snapshot.hardware
      el('about-hardware').textContent = report
      el('about-limits').textContent = limits
        ? `Memory budget: GPU ${limits.cardMib} MiB · Streaming ${limits.streamMib} MiB · ${limits.workers} workers`
        : 'Memory budget: layer defaults'
      const rows = checklistSteps(locations)
      const ready = rows.filter(step => step.done).length
      el('about-ready').textContent = ready === rows.length
        ? 'All setup steps are ready.'
        : `${ready} of ${rows.length} setup steps ready. Open Mac setup to finish.`
      renderChecklist()
    },
    get open() { return dialog.open },
  }
}
