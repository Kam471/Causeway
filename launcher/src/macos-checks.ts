import { invoke } from '@tauri-apps/api/core'
import { setupComparison } from './macos-compare'

const labels = {
  waiting: 'Waiting', running: 'Running', pass: 'Passed', fail: 'Failed', stopped: 'Stopped', skipped: 'Skipped',
}
type Row = { label: string; guest: boolean; log: boolean; status: keyof typeof labels; note: string }
const groups = ['wine', 'rosetta', 'loader', 'audio', 'graphics'] as const
type Options = Record<typeof groups[number], boolean>
type View = { id: number; options: Options; running: boolean; stopping: boolean; cancelled: boolean; saved: boolean; rows: Row[] }

const el = (id: string) => document.getElementById('checks-' + id)!
const button = (id: string) => el(id) as HTMLButtonElement
const input = (id: string) => el(id) as HTMLInputElement

export function setupChecks(
  task: (name: string, fn: () => Promise<void>) => Promise<void>,
  refresh: () => void,
  notice: (error: unknown) => void,
  readSession: () => Promise<void>,
  launchRevision: () => string,
) {
  let view: View | undefined
  const comparison = setupComparison(button('compare'), () => view?.saved ? view.id : null)
  let epoch = 0
  let timer = 0
  let stopping = false

  function controls(busy: boolean, ready: boolean, rosetta: boolean, wine: boolean, starting: boolean) {
    if (!rosetta) input('rosetta').checked = false
    if (!wine) input('wine').checked = false
    input('rosetta').disabled = !rosetta || busy
    input('wine').disabled = !wine || busy
    el('rosetta-note').textContent = rosetta ? 'Runs the Intel helper. macOS may offer to install Rosetta.'
      : 'Use the Mac test kit or a build with the Intel helper.'
    el('wine-note').textContent = wine
      ? 'Run the saved guest to check paths, CPU, files, memory, devices and controller messages.'
      : 'Choose the package, Wine and a prefix or bottle on Play.'
    el('extra').hidden = !input('wine').checked
    for (const name of ['loader', 'audio', 'graphics']) input(name).disabled = busy || el('extra').hidden
    const active = view?.running || starting
    button('compare').disabled = busy || !!active
    button('run').hidden = !!active
    button('run').disabled = !ready || busy
    button('cancel').hidden = !active
    button('cancel').disabled = !view?.running || view.stopping || stopping
    button('cancel').textContent = view?.stopping || stopping ? 'Stopping…' : 'Stop'
    button('show').hidden = !view?.saved || !!active
    button('show').disabled = busy
    for (const log of el('results').querySelectorAll('button')) log.disabled = busy
  }

  function render(next: View) {
    const old = view
    view = next
    if (old?.id !== next.id) {
      for (const group of groups) input(group).checked = next.options[group]
    }
    const rows = next.rows
    const failed = rows.filter(r => r.status === 'fail')
    const passed = rows.filter(r => r.status === 'pass').length
    const current = rows.find(r => r.status === 'running')
    const summary = el('state')
    summary.dataset.result = next.running || next.cancelled ? '' : failed.length ? 'failed' : 'passed'
    summary.textContent = next.stopping ? 'Stopping after the current check…'
      : next.running ? (passed + failed.length) + ' of ' + rows.length + ' done' + (current ? ' · ' + current.label : '')
        : [next.cancelled ? 'Stopped' : 'Last run', passed + ' passed', failed.length ? failed.length + ' failed' : ''].filter(Boolean).join(' · ')
    const progress = el('progress') as HTMLProgressElement
    progress.hidden = !next.running
    progress.max = rows.length
    progress.value = passed + failed.length
    const list = el('results')
    list.hidden = false
    const focus = next.running ? current : failed[0]
    // Preserve keyboard focus and scrolling across unchanged polls.
    if (old?.id !== next.id || old.running !== next.running || JSON.stringify(old.rows) !== JSON.stringify(rows)) {
      let target: HTMLElement | undefined
      list.replaceChildren(...rows.map((item, index) => {
        const row = document.createElement('div')
        row.className = 'row'
        row.dataset.status = item.status
        const detail = document.createElement('div')
        detail.className = 'detail'
        detail.textContent = item.label
        if (item.guest) {
          const guest = document.createElement('small')
          guest.textContent = 'Wine'
          detail.append(guest)
        }
        if (item.note) {
          const note = document.createElement('p')
          note.textContent = item.note
          detail.append(note)
        }
        const state = document.createElement('strong')
        state.textContent = labels[item.status]
        row.append(detail)
        if (item.log && !next.running) {
          const log = document.createElement('button')
          log.className = 'plain'
          log.textContent = 'Show log'
          log.setAttribute('aria-label', 'Show private log for ' + item.label + ' in Finder')
          log.addEventListener('click', () => {
            void task('finder', () => invoke('mac_reveal_report', { id: next.id, step: index }))
          })
          row.append(log)
        }
        row.append(state)
        if (item === focus) target = row
        return row
      }))
      if (old?.id !== next.id) list.scrollTop = 0
      const top = target ? target.getBoundingClientRect().top - list.getBoundingClientRect().top : 0
      if (!target) list.scrollTop = 0
      else if (top < 0 || top + target.offsetHeight > list.clientHeight) list.scrollTop += top - 12
    }
    el('note').textContent = next.running ? 'Native checks finish before stopping. Wine stops only the current test.'
      : next.saved ? 'Review summary.json before sharing. Keep session logs private.'
        : 'The summary could not be saved. Check access to the Logs folder.'
    refresh()
  }

  // One generation owns polling. A late status response or Stop reply
  // cannot undo the final result or act on a subsequent run.
  function poll(generation: number, starting = false) {
    window.clearTimeout(timer)
    timer = window.setTimeout(async () => {
      try {
        const next = await invoke<View>('mac_check_status')
        if (generation !== epoch) return
        if (next.running || !starting) render(next)
        if (next.running || starting) poll(generation, starting)
        else await readSession()
      } catch (err) {
        if (generation === epoch) {
          notice(err)
          if (view?.running || starting) poll(generation, starting)
        }
      }
    }, 350)
  }

  async function resume() {
    const current = await invoke<View>('mac_check_status')
    if (current.id) render(current)
    if (current.running) poll(++epoch)
    return current.running
  }

  el('options').addEventListener('change', refresh)
  button('run').addEventListener('click', () => {
    const wine = input('wine').checked && !input('wine').disabled
    const options = {
      rosetta: input('rosetta').checked && !input('rosetta').disabled, wine,
      loader: wine && input('loader').checked,
      audio: wine && input('audio').checked,
      graphics: wine && input('graphics').checked,
    }
    void task('checks', async () => {
      poll(++epoch, true)
      try {
        const next = await invoke<View>('mac_run_checks', { options, expected: wine ? launchRevision() : '' })
        render(next)
      } finally {
        ++epoch
        window.clearTimeout(timer)
        // Also recover the final rows after a local report write failed.
        if (!await resume()) await readSession()
      }
    })
  })
  button('cancel').addEventListener('click', async () => {
    if (!view?.running || stopping) return
    const id = view.id
    stopping = true
    refresh()
    try {
      const next = await invoke<View>('mac_cancel_checks', { id })
      if (view?.running && view.id === id) render(next)
    } catch (err) {
      if (view?.id === id) notice(err)
    } finally {
      stopping = false
      refresh()
    }
  })
  button('show').addEventListener('click', () => {
    if (view?.saved) void task('finder', () => invoke('mac_reveal_report', { id: view!.id }))
  })
  return { controls, resume, comparison, get running() { return !!view?.running } }
}
