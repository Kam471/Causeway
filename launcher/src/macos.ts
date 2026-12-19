import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { coastArt } from './coast'
import { icons } from './icons'
import './macos.css'

type Page = 'play' | 'settings' | 'console'
type Selection = 'game' | 'package' | 'wine' | 'prefix'
type Location = { selection: Selection; path: string | null; problem: string | null }
type Options = { seriesS: boolean; intro: boolean; frameRate: number | null; language: string | null }
type Overview = {
  version: string
  architecture: string
  languages: [string, string][]
  locations: Location[]
  options: Options
}
type Action = 'check' | 'runtime' | 'graphics' | 'play'
type Status = { id: number; action: Action | null; running: boolean; exit: string | null; output: string }
const jobs: Record<Action, string> = {
  check: 'Layer test', runtime: 'CPU and threads', graphics: 'D3D12 frame', play: 'Game',
}

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T
const button = (id: string) => $<HTMLButtonElement>(id)
const select = (id: string) => $<HTMLSelectElement>(id)
const pages: Page[] = ['play', 'settings', 'console']
const descriptions: Record<Selection, [string, string, keyof typeof icons]> = {
  game: ['Game folder', 'Contains MicrosoftGame.Config and the game executable.', 'folder'],
  package: ['Causeway folder', 'The Windows package containing play/bin/larp.exe.', 'stack'],
  wine: ['Wine executable', 'Select wine or wine64 from a trusted installation.', 'wrench'],
  prefix: ['Wine prefix', 'Use a dedicated prefix with drives for the selected folders and Mac Library.', 'monitor'],
}

let overview: Overview | undefined
let session: Status = { id: 0, action: null, running: false, exit: null, output: '' }
let page: Page = 'play'
let source: 'wine' | 'metal' = 'wine'
let metal: string | undefined
let pending = ''
let poll: number | undefined
let request = 0

$<HTMLImageElement>('coast').src = coastArt
for (const node of document.querySelectorAll<HTMLElement>('[data-icon]')) {
  node.innerHTML = icons[node.dataset.icon as keyof typeof icons]
}

function showPage(next: Page) {
  page = next
  for (const id of pages) $(id).hidden = page !== id
  for (const nav of document.querySelectorAll<HTMLElement>('[data-page]')) {
    if (nav.dataset.page === page) nav.setAttribute('aria-current', 'page')
    else nav.removeAttribute('aria-current')
  }
  document.querySelector('main')!.scrollTop = 0
  $(page + '-title').focus({ preventScroll: true })
  renderConsole()
}

function notice(error: unknown) {
  $('message').textContent = String(error)
  $('notice').hidden = false
  document.querySelector('main')!.scrollTop = 0
}

function pathRow({ selection, path, problem }: Location): HTMLElement {
  const [name, hint, icon] = descriptions[selection]
  const row = document.createElement('div')
  row.className = 'row'
  // Only static icons and local labels are markup. Paths and errors are text.
  row.innerHTML = `<i class="${problem ? '' : 'valid'}">${problem ? icons[icon] : icons.check}</i>
    <div class="detail"><strong>${name}</strong><p></p></div>
    <button data-select="${selection}" aria-label="${path ? 'Change' : 'Choose'} ${name}">${path ? 'Change…' : 'Choose…'}</button>`
  if (selection === 'game') row.querySelector('button')!.title = 'Choose game folder (⌘O)'
  const caption = row.querySelector('p')!
  caption.textContent = path || hint
  if (path) {
    caption.className = 'path'
    caption.title = path
    if (problem) {
      const warning = document.createElement('p')
      warning.className = 'problem'
      warning.textContent = problem
      caption.after(warning)
    }
    const forget = document.createElement('button')
    forget.dataset.forget = selection
    forget.className = 'plain'
    forget.title = 'Forget ' + name + ' without deleting files'
    forget.setAttribute('aria-label', forget.title)
    forget.innerHTML = icons.close
    row.append(forget)
  }
  return row
}

function render(snapshot: Overview) {
  overview = snapshot
  $('version').textContent = snapshot.version + ' · ' + snapshot.architecture
  const focused = document.activeElement as HTMLElement | null
  const field = focused?.dataset.select || focused?.dataset.forget
  $('paths').replaceChildren(...snapshot.locations.map(pathRow))
  if (field) document.querySelector<HTMLButtonElement>(`[data-select="${field}"]`)?.focus()
  select('language').replaceChildren(new Option('Layer default', ''),
    ...snapshot.languages.map(([tag, name]) => new Option(name, tag)))
  select('language').value = snapshot.options.language ?? ''
  select('rate').value = String(snapshot.options.frameRate ?? '')
  select('console-model').value = snapshot.options.seriesS ? 's' : 'x'
  $<HTMLInputElement>('intro').checked = snapshot.options.intro
  controls()
}

function controls() {
  const busy = !!pending || session.running
  const problems = overview?.locations.filter(row => row.problem) ?? []
  const canCheck = !!overview && !problems.some(row => row.selection !== 'game')
  button('metal').classList.toggle('suggested', !metal && !canCheck)
  button('check').disabled = busy || !canCheck
  select('test-kind').disabled = busy || !canCheck
  button('stop-test').disabled = !!pending
  button('launch').disabled = busy || !canCheck || problems.length > 0
  button('launch').querySelector('span')!.textContent = session.running && session.action === 'play' ? 'Running' : 'Play'
  button('metal').disabled = busy
  button('metal').textContent = pending === 'metal' ? 'Checking…' : 'Check Metal'
  button('refresh').disabled = !!pending
  for (const item of document.querySelectorAll<HTMLButtonElement>('#paths button')) item.disabled = busy
  for (const item of document.querySelectorAll<HTMLInputElement | HTMLSelectElement>('#options select, #options input')) {
    item.disabled = !overview || !!pending
  }
  const kind = select('test-kind').value
  $('readiness').textContent = session.running ? 'Wine is running. Open Console to follow the log.'
    : !canCheck ? 'Choose the package, Wine and prefix to test without a game.'
      : kind === 'graphics' ? 'Opens a temporary window. Requires a guest with guest-check.'
        : kind === 'runtime' ? 'Tests x64 features, threads and exceptions. Requires guest-check.'
          : problems.length ? 'Test the layer now or choose a game folder to enable Play.'
            : 'Paths checked. Play through Wine is experimental.'
}

async function task(name: string, operation: () => Promise<void>) {
  if (pending) return
  $('notice').hidden = true
  pending = name
  controls()
  try {
    await operation()
  } catch (error) {
    if (overview && name === 'options') {
      render(overview)
      $('saved').textContent = 'Changes could not be saved. The previous settings are still selected.'
    }
    notice(error)
  } finally {
    pending = ''
    controls()
  }
}

const refresh = () => task('refresh', async () => {
  render(await invoke<Overview>('mac_overview'))
  await updateSession()
})
function changePath(selection: string, forget = false) {
  if (session.running) return
  void task('path', async () => render(await invoke<Overview>(forget ? 'mac_forget' : 'mac_choose', { selection })))
}

function renderConsole() {
  if (page !== 'console') return
  const isMetal = source === 'metal'
  button('metal-output').setAttribute('aria-pressed', String(isMetal))
  button('wine-output').setAttribute('aria-pressed', String(!isMetal))
  const follow = $<HTMLInputElement>('follow')
  follow.parentElement!.hidden = isMetal
  const job = session.action ? jobs[session.action] : ''
  button('stop-test').hidden = isMetal || !session.running || session.action === 'play'
  $('session').textContent = isMetal ? 'Synthetic Metal checks'
    : session.running ? job + ' running' : session.exit ? job + ' · ' + session.exit : 'No Wine session yet'
  const output = $('output')
  const text = isMetal ? metal || 'Choose Check Metal on Play to run a synthetic test.'
    : session.output || (session.running ? 'Waiting for output…' : 'Choose Test layer or Play to see the session log here.')
  if (output.textContent !== text) {
    output.textContent = text
    if (isMetal || follow.checked) output.scrollTop = isMetal ? 0 : output.scrollHeight
  }
  $('console-hint').textContent = isMetal ? 'Times include submission, readback and the CPU comparison. They do not measure game FPS.'
    : 'Showing the last 64 KiB. Review logs for personal paths before sharing.'
}

function applyStatus(next: Status) {
  request++ // discard any earlier in-flight status read
  session = next
  controls()
  renderConsole()
  window.clearTimeout(poll)
  if (next.running) poll = window.setTimeout(() => updateSession().catch(notice), 800)
}
async function updateSession() {
  const current = ++request
  window.clearTimeout(poll)
  try {
    const next = await invoke<Status>('mac_status')
    if (current === request) applyStatus(next)
  } catch (error) {
    if (current !== request) return
    if (session.running) poll = window.setTimeout(() => updateSession().catch(notice), 1500)
    throw error
  }
}

function start(action: Action) {
  void task(action, async () => {
    applyStatus(await invoke<Status>('mac_start', { action }))
    source = 'wine'
    showPage('console')
  })
}

function runMetal() {
  void task('metal', async () => {
    $('metal-status').textContent = 'Checking transfers and offscreen drawing…'
    $('results').hidden = true
    $('metal-status').classList.remove('problem')
    try {
      const result = await invoke<{ device: string; summary: string }>('mac_metal')
      metal = result.summary
      $('metal-status').textContent = 'Transfers and drawing passed on ' + result.device + '.'
    } catch (error) {
      $('metal-status').classList.add('problem')
      metal = String(error)
      $('metal-status').textContent = 'The Metal check failed. Open Results for details.'
    }
    $('results').hidden = false
    renderConsole()
  })
}

function saveOptions() {
  const options: Options = {
    seriesS: select('console-model').value === 's',
    frameRate: Number(select('rate').value) || null,
    language: select('language').value || null,
    intro: $<HTMLInputElement>('intro').checked,
  }
  void task('options', async () => {
    render(await invoke<Overview>('mac_options', { options }))
    $('saved').textContent = 'Saved on this Mac. Changes apply next time you play.'
  })
}

document.addEventListener('click', event => {
  const el = (event.target as Element).closest('button')
  if (!el || el.disabled) return
  const { page: next, select: pick, forget, folder } = el.dataset
  if (next) showPage(next as Page)
  if (pick || forget) changePath((pick || forget)!, !!forget)
  if (folder) void task('finder', () => invoke('mac_finder', { folder }))
  switch (el.id) {
    case 'refresh': case 'retry': void refresh(); break
    case 'dismiss': $('notice').hidden = true; break
    case 'launch': start('play'); break
    case 'check': {
      const kind = select('test-kind').value
      if (kind === 'check' || kind === 'runtime' || kind === 'graphics') start(kind)
      break
    }
    case 'stop-test':
      void task('stop', async () => applyStatus(await invoke<Status>('mac_stop_test', { id: session.id })))
      break
    case 'metal': runMetal(); break
    case 'results': source = 'metal'; showPage('console'); break
    case 'metal-output': source = 'metal'; renderConsole(); break
    case 'wine-output': source = 'wine'; renderConsole(); break
  }
})
$('options').addEventListener('change', saveOptions)
$('test-kind').addEventListener('change', controls)
$('follow').addEventListener('change', () => {
  if ($<HTMLInputElement>('follow').checked) $('output').scrollTop = $('output').scrollHeight
})

// These events also cover the native menu accelerators. Handling the same
// Command key combinations in the webview would open two pickers.
void listen<string>('mac-action', ({ payload }) => {
  if (payload === 'settings' || payload === 'console') showPage(payload)
  if (payload === 'refresh') void refresh()
  if (payload === 'game') { showPage('play'); changePath('game') }
  if (payload === 'busy') notice('Quit the game or wait for the layer test to finish before closing Causeway.')
}).catch(notice)
void refresh()
