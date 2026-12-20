import { setupPreparation, type Preparation, type Progress } from './macos-prepare'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { setupSearch, type Page } from './macos-search'
import { setupProfiles } from './macos-profiles'
import { setupRunHistory } from './macos-history'
import type { Completed } from './macos-history-data'
import { setupHome } from './macos-home'
import { setupAppearance } from './macos-appearance'
import { icons } from './icons'
import { setupChecks } from './macos-checks'
import { setupConsole } from './macos-console'
import { setupAbout } from './macos-about'
import { setupCache } from './macos-cache'
import { setupSaves } from './macos-saves'
import { setupF10 } from './macos-f10'
import { setupGamepads } from './macos-gamepads'
import type { Tuning } from './macos-tune'
import { setupDisplay } from './macos-display'
import { PlayFrames, type Power } from './macos-frame-data'
import { renderFrames } from './macos-frames'
import './macos.css'
import './archivo.css'
import './play-choices.css'
import './macos-home.css'
import './macos-accessibility.css'

type Selection = 'game' | 'package' | 'wine' | 'prefix'
type Location = { selection: Selection; path: string | null; problem: string | null }
type Controls = Tuning & {
  layout: 'auto' | 'controller' | 'standard' | 'pc'
  aimSpeed: number | null; vehicleLook: number | null; mapWheel: boolean; fastSwipe: boolean; rawThread: boolean
  throttle: number | null; triggerKeys: boolean; flightMouse: boolean
  menuF6: boolean; legacyWheel: boolean; padPoll: number | null; padWake: boolean; deadzone: boolean; hidePointer: boolean; padMenu: boolean
}
export type Options = {
  controls: Controls
  backupBeforePlay: boolean; seriesS: boolean; intro: boolean; frameRate: number | null; language: string | null
  d3dMetal: boolean; sharedLimits: boolean; legacyMemory: boolean; legacyShaders: boolean
  legacyMesh: boolean; legacyLink: boolean; legacyReplay: boolean; legacyWeights: boolean; legacyTriangle: boolean; legacyViews: boolean; legacyRgb32: boolean; legacyQueue: boolean; legacyIndex: boolean; library: boolean; legacySplitUnknown: boolean; tiles: boolean; legacyLockRecovery: boolean; legacyVolume: boolean; legacySize: boolean; legacyOffsets: boolean; legacyGradients: boolean; legacyGather: boolean; lightCopy: boolean; legacyAtomics: boolean; legacyBallot: boolean; umax: boolean; legacyStores: boolean; legacyTls: boolean; legacyZero: boolean; legacyClwb: boolean; splitWide: boolean; legacyFocus: boolean; legacyKeys: boolean; legacyScroll: boolean; legacyPressure: boolean; legacyBudget: boolean; legacyOutput: boolean; legacySpatialWait: boolean; spatialRetry: boolean; cushion: boolean; applePads: boolean; appleRumble: boolean; legacyReports: boolean; legacyMonitor: boolean; stereoMix: boolean; legacyAvx: boolean; legacyTranslator: boolean
  resolution: string | null; borderless: boolean | null; rayTracing: string | null
  presentMax: 720 | 1080 | 1440 | null
  upscaler: 'layer' | 'game' | 'fsrUltraPerformance' | 'fsrPerformance' | 'fsrBalanced' | 'fsrQuality' | 'fsrUltraQuality' | 'fsrNative'
  rayWalks: 'auto' | 'software' | 'requireDxr'
}
export type Overview = {
  version: string
  architecture: string
  rosetta: boolean
  crossover: boolean
  backup_override: boolean | null
  fsr_available: boolean
  f10_enabled: boolean
  shared_home: boolean
  history_enabled: boolean
  profiles_enabled: boolean
  active_profile: string | null
  launch_revision: string | null
  hardware: { report: string; limits: { cardMib: number; streamMib: number; workers: number } | null }
  resolutions: string[]
  languages: [string, string][]
  locations: Location[]
  options: Options
}
type Action = Preparation | 'check' | 'runtime' | 'loader' | 'files' | 'memory' | 'devices' | 'gamepads' | 'audio' | 'spatial' | 'graphics' | 'preflight' | 'play'
export type Status = { completed?: Completed | null; trial?: boolean; monitoring?: boolean; power?: Power | null; progress?: Progress | null; id: number; action: Action | null; running: boolean; exit: string | null; output: string }
const jobs: Record<Action, string> = {
  check: 'Layer test', runtime: 'CPU and threads', loader: 'Image loader', files: 'File access', memory: 'Memory', devices: 'Audio and input', gamepads: 'Apple controllers', audio: 'Silent playback', spatial: 'Spatial audio',
  graphics: 'D3D12 frame', preflight: 'Import check', play: 'Game',
  translate: 'Shader translation', prepareUsed: 'Used pipelines', prepareAll: 'Recorded pipelines',
}
const testNotes = new Map([
  ['runtime', 'Checks x64 arithmetic, the clock, threads and exceptions.'],
  ['files', 'Exchanges temporary files with Wine in both data and cache folders.'],
  ['loader', 'Loads a built-in test program and checks imports and worker threads.'],
  ['memory', 'Tests dirty pages, remapping, partial commits and translated writes and clears.'],
  ['devices', 'Checks simulated controls and reports input counts and audio format.'],
  ['gamepads', 'Checks synthetic controls and motor replies. No button reads or vibration.'],
  ['audio', 'Streams silence and checks that the playback clock advances after restart.'],
  ['spatial', 'Checks two static audio objects with silence across two starts.'],
  ['graphics', 'Presents four D3D12 frames at two sizes in a temporary window.'],
])

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T
const button = (id: string) => $<HTMLButtonElement>(id)
const select = (id: string) => $<HTMLSelectElement>(id)
const pages: Page[] = ['play', 'mac', 'checks', 'saves', 'settings', 'profiles', 'console']
const checks = setupChecks(task, controls, notice, updateSession, () => overview?.launch_revision ?? '')
const saves = setupSaves(task)
const cachePanel = setupCache()
const f10 = setupF10(task)
const display = setupDisplay(select('resolution'), $('resolution-note'))
const padViewer = setupGamepads({
  read: () => overview!.options.controls,
  async save(draft) {
    if (pending || session.running || checks.running || !overview) throw new Error('Finish the current operation first.')
    const options = overview.options
    render(await saveProfile({ ...options, controls: { ...options.controls, ...draft } }))
    $('saved').textContent = 'Saved the controller settings for the next Play.'
    controls()
  },
})
const preparation = setupPreparation(start)
const preflightDialog = $<HTMLDialogElement>('preflight-dialog')
const prefixDialog = $<HTMLDialogElement>('prefix-dialog')
const rosettaDialog = $<HTMLDialogElement>('rosetta-dialog')
const descriptions: Record<Selection, [string, string, keyof typeof icons]> = {
  game: ['Game folder', 'Contains MicrosoftGame.Config and the game executable.', 'folder'],
  package: ['Causeway folder', 'The Windows package containing play/bin/larp.exe.', 'stack'],
  wine: ['Wine executable', 'Choose a Wine or CrossOver app, wine or wine64.', 'wrench'],
  prefix: ['Wine prefix', 'Choose a dedicated prefix or create one with Wine.', 'monitor'],
}

let overview: Overview | undefined
let session: Status = { id: 0, action: null, running: false, exit: null, output: '' }
let page: Page = 'play'
const frames = new PlayFrames()
let source: 'wine' | 'metal' | 'frames' = 'wine'
let metal: string | undefined
let pending = ''
let poll: number | undefined
let request = 0

const appearance = setupAppearance()
const consoleView = setupConsole()
const about = setupAbout(() => showPage('mac'))
const search = setupSearch(showPage)
const home = setupHome(search.jump, frameCap)
const runs = setupRunHistory()
const profiles = setupProfiles(task, render, saveProfile, trial => start('play', undefined, trial))
for (const node of document.querySelectorAll<HTMLElement>('[data-icon]')) {
  // The Mac title bar handles dragging. The shared mark lives in the sidebar here.
  node.innerHTML = icons[node.dataset.icon as keyof typeof icons].replace(' data-tauri-drag-region', '')
}

function showPage(next: Page) {
  saves.close()
  rosettaDialog.close()
  page = next
  for (const id of pages) $(id).hidden = page !== id
  for (const nav of document.querySelectorAll<HTMLElement>('[data-page]')) {
    if (nav.dataset.page === page) nav.setAttribute('aria-current', 'page')
    else nav.removeAttribute('aria-current')
  }
  document.querySelector('main')!.scrollTop = 0
  $(page + '-title').focus({ preventScroll: true })
  if (page === 'profiles') profiles.refresh()
  if (page === 'saves') saves.refresh()
  if (page === 'mac') void display.refresh()
  if (page === 'settings') cachePanel.refresh()
  renderConsole()
}

function notice(error: unknown) {
  $('message').textContent = String(error)
  $('notice').hidden = false
  document.querySelector('main')!.scrollTop = 0
}

function pathRow({ selection, path, problem }: Location): HTMLElement {
  const crossover = overview?.crossover
  const [label, note, icon] = descriptions[selection]
  const name = crossover && selection === 'prefix' ? 'CrossOver bottle'
    : crossover && selection === 'wine' ? 'CrossOver executable' : label
  const hint = crossover && selection === 'prefix' ? 'Choose a dedicated bottle you created in CrossOver.' : note
  const row = document.createElement('div')
  row.className = 'row'
  // Only static icons and local labels are markup. Paths and errors are text.
  row.innerHTML = `<i class="${problem ? '' : 'valid'}">${problem ? icons[icon] : icons.check}</i>
    <div class="detail"><strong>${name}</strong><p></p></div>
    <button data-select="${selection}" aria-label="${path ? 'Change' : 'Choose'} ${name}">${path ? 'Change…' : 'Choose…'}</button>`
  if (selection === 'prefix' && !path && selectedWine() && !crossover) {
    const create = document.createElement('button')
    create.id = 'prefix-new'
    create.setAttribute('aria-label', 'Create a new Wine prefix')
    create.setAttribute('aria-haspopup', 'dialog')
    create.textContent = 'New…'
    row.insertBefore(create, row.querySelector('button'))
  }
  if (selection === 'game') {
    row.querySelector('button')!.title = 'Choose game folder (⌘O)'
    if (path && !problem) {
      const check = document.createElement('button')
      check.id = 'check-imports'
      check.textContent = 'Check imports…'
      check.setAttribute('aria-haspopup', 'dialog')
      row.insertBefore(check, row.querySelector('button'))
    }
  }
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
  appearance.enable(snapshot.shared_home)
  search.enable(snapshot.shared_home)
  home.profile(snapshot)
  runs.enable(snapshot.history_enabled)
  document.querySelector<HTMLButtonElement>('[data-page=profiles]')!.hidden = !snapshot.profiles_enabled
  if (!snapshot.profiles_enabled && page === 'profiles') showPage('play')
  $('version').textContent = snapshot.version + ' · ' + snapshot.architecture
  $('hardware').textContent = snapshot.hardware.report
  about.update(snapshot)
  $('rosetta').hidden = !snapshot.rosetta
  const { limits } = snapshot.hardware
  $('limits-note').textContent = limits
    ? `GPU ${limits.cardMib} MiB · Streaming ${limits.streamMib ? limits.streamMib + ' MiB' : 'auto'} · ${limits.workers} workers`
    : 'Unified memory limits unavailable. Use the layer defaults.'
  select('backend').value = snapshot.options.d3dMetal ? 'metal' : 'configured'
  $('metal-profile-status').textContent = snapshot.options.d3dMetal ? 'D3DMetal profile selected' : 'D3DMetal profile off'
  $('backend-note').textContent = snapshot.options.d3dMetal
    ? 'Set up D3DMetal first. Requests AVX and a separate cache.'
    : 'Uses your existing Wine configuration.'
  $<HTMLInputElement>('limits').checked = snapshot.options.sharedLimits
  $<HTMLInputElement>('wine-memory').checked = !snapshot.options.legacyMemory
  $<HTMLInputElement>('wine-shaders').checked = !snapshot.options.legacyShaders
  $<HTMLInputElement>('metal-mesh').checked = !snapshot.options.legacyMesh
  $<HTMLInputElement>('mesh-link').checked = !snapshot.options.legacyLink
  $<HTMLInputElement>('mesh-replay').checked = !snapshot.options.legacyReplay
  $<HTMLInputElement>('mesh-weights').checked = !snapshot.options.legacyWeights
  $<HTMLInputElement>('triangle-weights').checked = !snapshot.options.legacyTriangle
  $<HTMLInputElement>('metal-views').checked = !snapshot.options.legacyViews
  $<HTMLInputElement>('metal-rgb32').checked = !snapshot.options.legacyRgb32
  $<HTMLInputElement>('metal-queue').checked = !snapshot.options.legacyQueue
  $<HTMLInputElement>('metal-index').checked = !snapshot.options.legacyIndex
  $<HTMLInputElement>('metal-library').checked = snapshot.options.library
  $<HTMLInputElement>('metal-split-unknown').checked = !snapshot.options.legacySplitUnknown
  $<HTMLInputElement>('metal-tiles').checked = snapshot.options.tiles
  $<HTMLInputElement>('metal-lock-recovery').checked = !snapshot.options.legacyLockRecovery
  $<HTMLInputElement>('metal-volume').checked = !snapshot.options.legacyVolume
  $<HTMLInputElement>('metal-size').checked = !snapshot.options.legacySize
  $<HTMLInputElement>('metal-offsets').checked = !snapshot.options.legacyOffsets
  $<HTMLInputElement>('metal-gradients').checked = !snapshot.options.legacyGradients
  $<HTMLInputElement>('metal-gather').checked = !snapshot.options.legacyGather
  $<HTMLInputElement>('metal-light-copy').checked = snapshot.options.lightCopy
  $<HTMLInputElement>('metal-atomics').checked = !snapshot.options.legacyAtomics
  $<HTMLInputElement>('metal-ballot').checked = !snapshot.options.legacyBallot
  $<HTMLInputElement>('metal-umax').checked = snapshot.options.umax
  $<HTMLInputElement>('rosetta-stores').checked = !snapshot.options.legacyStores
  $<HTMLInputElement>('apple-pads').checked = snapshot.options.applePads
  $<HTMLInputElement>('apple-rumble').checked = snapshot.options.appleRumble
  $<HTMLInputElement>('backup-before-play').checked = snapshot.backup_override ?? snapshot.options.backupBeforePlay
  $('backup-note').textContent = snapshot.backup_override != null
    ? 'Set by LARP_APPLE_BACKUP for this session. Your saved preference is unchanged.'
    : 'Create a verified copy of each changed save folder. Pause launch if a backup fails.'
  $<HTMLInputElement>('wine-monitor').checked = !snapshot.options.legacyMonitor
  $<HTMLInputElement>('wine-reports').checked = !snapshot.options.legacyReports
  $<HTMLInputElement>('stereo-mix').checked = snapshot.options.stereoMix
  $<HTMLInputElement>('wine-tls').checked = !snapshot.options.legacyTls
  $<HTMLInputElement>('rosetta-zero').checked = !snapshot.options.legacyZero
  $<HTMLInputElement>('rosetta-clwb').checked = !snapshot.options.legacyClwb
  $<HTMLInputElement>('rosetta-wide').checked = snapshot.options.splitWide
  $<HTMLInputElement>('rosetta-focus').checked = !snapshot.options.legacyFocus
  $<HTMLInputElement>('rosetta-keys').checked = !snapshot.options.legacyKeys
  $<HTMLInputElement>('rosetta-scroll').checked = !snapshot.options.legacyScroll
  const input = snapshot.options.controls
  select('controls-layout').value = input.layout
  $('controls-note').textContent = {
    auto: 'Click for mouse look. Switch to a controller at any time.',
    controller: 'Keep the pointer free. The controller takes priority.',
    standard: 'Use standard keyboard bindings. Click to capture the mouse.',
    pc: 'Direct mouse look with WASD driving and flight keys.',
  }[input.layout]
  select('throttle').value = input.throttle?.toString() ?? ''
  select('aim-speed').value = input.aimSpeed?.toString() ?? ''
  select('vehicle-look').value = input.vehicleLook?.toString() ?? ''
  $<HTMLInputElement>('map-wheel').checked = input.mapWheel
  $<HTMLInputElement>('fast-swipe').checked = input.fastSwipe
  $<HTMLInputElement>('raw-thread').checked = input.rawThread
  $<HTMLInputElement>('trigger-keys').checked = input.triggerKeys
  $<HTMLInputElement>('flight-mouse').checked = input.flightMouse
  select('menu-key').value = input.menuF6 ? 'f6' : 'f10'
  $<HTMLInputElement>('wheel-release').checked = !input.legacyWheel
  select('pad-poll').value = input.padPoll?.toString() ?? ''
  $<HTMLInputElement>('pad-wake').checked = input.padWake
  $<HTMLInputElement>('pad-deadzone').checked = input.deadzone
  $('pad-deadzone-note').textContent = input.tune
    ? 'Custom dead zones are active. Clear them in Tune and test to return to this setting.'
    : 'Use the standard XInput dead zones for Wine and Apple gamepads.'
  const tune = input.tune
  const details = [
    tune ? 'Left ' + tune.left + '%, right ' + tune.right + '%, triggers ' + tune.trigger + '%' + (tune.smooth ? ', smooth' : '') : '',
    { off: '', ab: 'Swap A and B', xy: 'Swap X and Y', both: 'Swap both pairs' }[input.face],
    input.vibration != null ? 'Vibration ' + input.vibration + '%' : '',
  ].filter(Boolean)
  $('pad-tune-note').textContent = details.join(' · ') || 'Adjust both sticks, triggers, face buttons and vibration.'
  $<HTMLInputElement>('pad-hide').checked = input.hidePointer
  $<HTMLInputElement>('pad-menu').checked = input.padMenu
  $<HTMLInputElement>('apple-pressure').checked = !snapshot.options.legacyPressure
  $<HTMLInputElement>('apple-budget').checked = !snapshot.options.legacyBudget
  $<HTMLInputElement>('follow-output').checked = !snapshot.options.legacyOutput
  $<HTMLInputElement>('spatial-wait').checked = !snapshot.options.legacySpatialWait
  $<HTMLInputElement>('spatial-retry').checked = snapshot.options.spatialRetry
  $<HTMLInputElement>('pcm-cushion').checked = snapshot.options.cushion
  $<HTMLInputElement>('rosetta-avx').checked = !snapshot.options.legacyAvx
  $<HTMLInputElement>('rosetta-translator').checked = !snapshot.options.legacyTranslator
  display.render(snapshot.resolutions, snapshot.options.resolution)
  select('window-mode').value = snapshot.options.borderless == null ? '' : snapshot.options.borderless ? 'borderless' : 'window'
  select('present-max').value = String(snapshot.options.presentMax ?? '')
  select('ray-walks').value = snapshot.options.rayWalks
  select('rays').value = snapshot.options.rayTracing ?? ''
  const focused = document.activeElement as HTMLElement | null
  const field = focused?.dataset.select || focused?.dataset.forget
  $('paths').replaceChildren(...snapshot.locations.map(pathRow))
  if (field) document.querySelector<HTMLButtonElement>(`[data-select="${field}"]`)?.focus()
  select('language').replaceChildren(new Option('Layer default', ''),
    ...snapshot.languages.map(([tag, name]) => new Option(name, tag)))
  select('language').value = snapshot.options.language ?? ''
  select('rate').value = String(snapshot.options.frameRate ?? '')
  select('console-model').value = snapshot.options.seriesS ? 's' : 'x'
  const { upscaler, seriesS } = snapshot.options
  select('upscaler').querySelector('optgroup')!.disabled = !snapshot.fsr_available
  select('upscaler').value = upscaler
  $('upscaler-note').textContent = upscaler === 'game' ? 'Use the game’s own upscaler without FSR.'
    : !snapshot.fsr_available ? upscaler === 'layer' ? 'Optional FSR libraries were not found in this package.'
      : 'FSR is unavailable. Choose Layer default or check play/bin/fsr before playing.'
    : upscaler === 'fsrNative' && seriesS ? 'Native AA needs Series X. Series S will use FSR Quality.'
    : upscaler === 'layer' ? 'Select FSR only if you trust the libraries in this package.'
    : 'Play will load FSR from this package if supported. Frame generation stays separate.'
  $<HTMLInputElement>('intro').checked = snapshot.options.intro
  controls()
}

function controls() {
  const busy = !!pending || session.running || checks.running
  saves.controls(busy, session.running)
  cachePanel.controls(busy)
  profiles.controls(busy, overview)
  $<HTMLInputElement>('backup-before-play').disabled = busy || !overview || overview.backup_override != null
  const problems = overview?.locations.filter(row => row.problem) ?? []
  const canCheck = !!overview && !problems.some(row => row.selection !== 'game')
  checks.controls(busy, !!overview, !!overview?.rosetta, canCheck, pending === 'checks')
  button('metal').classList.toggle('suggested', !metal && !canCheck)
  button('check').disabled = busy || !canCheck
  select('test-kind').disabled = busy || !canCheck
  button('stop-test').disabled = !!pending
  button('launch').disabled = busy || !canCheck || problems.length > 0
  if (overview?.shared_home) {
    $('play-title').textContent = session.running && session.action === 'play' ? 'Now playing'
      : !canCheck ? 'Set up to play' : problems.length ? 'Choose a game' : 'Ready to launch'
  }
  button('launch').querySelector('span')!.textContent = session.running && session.action === 'play' ? 'Running' : 'Play'
  button('prefix-create').disabled = busy
  button('prefix-cancel').disabled = pending === 'prefix'
  button('pads-open').disabled = button('pads-settings').disabled = !overview || busy
  button('metal').disabled = busy
  button('rosetta').disabled = button('rosetta-run').disabled = !overview?.rosetta || busy
  button('metal').textContent = pending === 'metal' ? 'Checking…' : 'Check Metal'
  button('refresh').disabled = !!pending || checks.running
  for (const item of document.querySelectorAll<HTMLButtonElement>('#paths button')) item.disabled = busy
  const imports = document.getElementById('check-imports') as HTMLButtonElement | null
  if (imports) imports.disabled = button('launch').disabled
  f10.controls(!!overview?.f10_enabled, busy)
  preparation.controls(button('launch').disabled)
  button('preflight-start').disabled = button('launch').disabled
  button('baseline').disabled = !overview || busy
  for (const item of document.querySelectorAll<HTMLInputElement | HTMLSelectElement>(':is(#options,#wine-options,#rosetta-options,#metal-options,#mac-options) :is(select,input)')) {
    item.disabled = !overview || busy || (item.id === 'pad-deadzone' && !!overview.options.controls.tune)
  }
  const layout = overview?.options.controls.layout
  if (layout === 'controller') {
    select('aim-speed').disabled = true
    $<HTMLInputElement>('wheel-release').disabled = true
  }
  if (layout === 'controller' || layout === 'pc') $<HTMLInputElement>('rosetta-scroll').disabled = true
  if (layout !== 'pc') {
    for (const id of ['trigger-keys', 'flight-mouse', 'throttle', 'vehicle-look', 'map-wheel', 'fast-swipe', 'raw-thread']) {
      $<HTMLInputElement | HTMLSelectElement>(id).disabled = true
    }
  }
  if (!overview?.options.applePads) $<HTMLInputElement>('apple-rumble').disabled = true
  if (overview?.options.stereoMix) {
    for (const id of ['spatial-wait', 'spatial-retry']) $<HTMLInputElement>(id).disabled = true
  }
  if (!overview?.options.stereoMix) {
    for (const id of ['follow-output', 'pcm-cushion']) $<HTMLInputElement>(id).disabled = true
  }
  if (!overview?.hardware.limits && !overview?.options.sharedLimits) $<HTMLInputElement>('limits').disabled = true
  const kind = select('test-kind').value
  const protecting = pending === 'play' && (overview?.backup_override ?? overview?.options.backupBeforePlay)
  $('readiness').textContent = protecting ? 'Checking save backups before starting Wine…'
    : checks.running || pending === 'checks' ? 'Open Checks to follow the tests or stop.'
    : session.running ? 'Wine is running. Open Console to follow the log.'
    : !canCheck && overview?.crossover ? 'Choose the package and an existing CrossOver bottle to test without a game.'
    : !canCheck ? 'Choose the package, Wine and prefix to test without a game.'
      : testNotes.get(kind) ?? (problems.length ? 'Test the layer now or choose a game folder to enable Play.'
        : 'Paths checked. Play through Wine is experimental.')
  home.controls(busy, session, $('readiness').textContent ?? '')
}

async function task(name: string, operation: () => Promise<void>) {
  if (pending || checks.running) return
  $('notice').hidden = true
  pending = name
  controls()
  try {
    await operation()
  } catch (error) {
    if (overview && name === 'options') {
      render(overview)
      $('saved').textContent = $('mac-saved').textContent = 'Changes could not be saved. The previous settings are still selected.'
    }
    notice(error)
  } finally {
    pending = ''
    controls()
  }
}

const refresh = () => task('refresh', async () => {
  render(await invoke<Overview>('mac_overview'))
  if (!await checks.resume()) await updateSession()
})
function changePath(selection: string, forget = false) {
  if (session.running) return
  void task('path', async () => render(await invoke<Overview>(forget ? 'mac_forget' : 'mac_choose', { selection })))
}

function renderConsole() {
  if (page !== 'console') return
  const canMonitor = session.action === 'play' && !!session.monitoring
  button('frames-output-tab').hidden = !canMonitor
  if (!canMonitor && source === 'frames') source = 'wine'
  const showFrames = source === 'frames'
  const monitor = button('fps-monitor')
  monitor.disabled = !canMonitor
  monitor.title = canMonitor ? 'Show rendered FPS and frame times' : 'Start Play with the frame monitor enabled in Wine settings.'
  if (page === 'console') {
    const consoleLink = document.querySelector<HTMLButtonElement>('[data-page=console]')!
    const active = showFrames && !monitor.hidden ? monitor : consoleLink
    const inactive = active === monitor ? consoleLink : monitor
    active.setAttribute('aria-current', 'page')
    inactive.removeAttribute('aria-current')
  } else monitor.removeAttribute('aria-current')
  $('frames').hidden = !showFrames
  $('output').hidden = showFrames
  button('frames-output-tab').setAttribute('aria-pressed', String(showFrames))
  const isMetal = source === 'metal'
  button('metal-output').setAttribute('aria-pressed', String(isMetal))
  button('wine-output').setAttribute('aria-pressed', String(source === 'wine'))
  const follow = $<HTMLInputElement>('follow')
  follow.parentElement!.hidden = source !== 'wine'
  const job = session.trial ? 'One-time profile' : session.action ? jobs[session.action] : ''
  button('stop-test').hidden = isMetal || !session.running || session.action === 'play'
  const progress = preparation.status(session.action, !isMetal && session.running, session.progress)
  $('session').textContent = isMetal ? 'Synthetic Metal checks'
    : progress || (session.running ? job + ' running' : session.exit ? job + ' · ' + session.exit : 'No Wine session yet')
  $('console-find').hidden = showFrames
  if (showFrames) {
    renderFrames(frames, session.running)
    $('console-hint').textContent = 'Accepted presents include generated frames. Screen refresh is separate. The graph uses up to 60 seconds of focused play. Lows and P99 need 100 frames.'
    return
  }
  const placeholder = isMetal ? !metal : !session.output
  const text = isMetal ? metal || 'Choose Check Metal on Play to run a synthetic test.'
    : session.output || (session.running ? 'Waiting for output…' : 'Choose Test layer or Play to see the session log here.')
  consoleView.show(text, isMetal ? 'metal' : 'wine', placeholder)
  $('console-hint').textContent = isMetal ? 'Times include submission, readback and the CPU comparison. They do not measure game FPS.'
    : session.action === 'preflight' || session.action === 'translate' || session.action === 'prepareUsed' || session.action === 'prepareAll'
      ? 'Showing the last 64 KiB. This log contains local paths and installation details. Keep it private.'
      : 'Showing the last 64 KiB. Review logs for personal paths before sharing.'
}

function applyStatus(next: Status, started = false) {
  request++ // discard any earlier in-flight status read
  const finished = session.running && !next.running
  session = next
  frames.update(next.action === 'play' && next.monitoring ? next.id : undefined, next.output, next.power)
  if (finished || started) runs.record(next, frames)
  controls()
  if (finished && page === 'saves') saves.refresh()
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

function isTest(kind: string): kind is Exclude<Action, 'play' | 'preflight' | Preparation> {
  return kind === 'check' || testNotes.has(kind)
}

function start(action: Action, confirmed?: string[], trial?: { name: string; expected: string }) {
  const expected = overview?.launch_revision ?? null
  void task(action, async () => {
    applyStatus(await invoke<Status>('mac_start', { action, confirmed, expected, ...(trial && { trial }) }), true)
    source = 'wine'
    showPage('console')
  })
}

let importSelection: string[] | undefined

function confirmImports() {
  if (!overview || button('launch').disabled) return
  const path = overview.locations.find(location => location.selection === 'game')?.path
  if (!path) return
  importSelection = overview.locations.map(row => row.path ?? '')
  $('preflight-path').textContent = path
  preflightDialog.showModal()
}

function checkImports() {
  if (!overview || !preflightDialog.open || button('launch').disabled) return
  const confirmed = importSelection
  if (!confirmed) return
  importSelection = undefined
  preflightDialog.close()
  start('preflight', confirmed)
}

function selectedWine() {
  const item = overview?.locations.find(row => row.selection === 'wine')
  return item?.path && !item.problem ? item.path : null
}

function confirmPrefix() {
  const wine = selectedWine()
  if (!wine || overview?.crossover || session.running || pending || overview?.locations.find(row => row.selection === 'prefix')?.path) return
  $('prefix-wine').textContent = wine
  $('prefix-result').textContent = ''
  prefixDialog.showModal()
}

function createPrefix() {
  const wine = selectedWine()
  if (!prefixDialog.open || !wine || session.running || $('prefix-wine').textContent !== wine) return
  void task('prefix', async () => {
    const result = $('prefix-result')
    result.dataset.state = 'running'
    result.textContent = 'Waiting for Wine to finish setup. This can take a couple of minutes.'
    try {
      render(await invoke<Overview>('mac_new_prefix', { wine }))
      prefixDialog.close()
      document.querySelector<HTMLButtonElement>('[data-select=prefix]')?.focus()
    } catch (error) {
      result.textContent = String(error)
      result.dataset.state = 'failed'
    }
  })
}

prefixDialog.addEventListener('cancel', event => {
  if (pending === 'prefix') event.preventDefault()
})

function runRosetta() {
  if (!rosettaDialog.open || !overview?.rosetta || session.running) return
  void task('rosetta', async () => {
    const result = $('rosetta-result')
    result.dataset.state = 'running'
    result.textContent = 'Verifying the app and checking x64 arithmetic…'
    try {
      const check = await invoke<{ passed: boolean; summary: string }>('mac_rosetta')
      result.textContent = check.summary
      result.dataset.state = check.passed ? 'passed' : 'failed'
    } catch (error) {
      result.textContent = String(error)
      result.dataset.state = 'failed'
    }
    button('rosetta-run').textContent = 'Check again'
  })
}

function runMetal() {
  void task('metal', async () => {
    $('metal-status').textContent = 'Checking transfers, drawing and texture sampling…'
    $('results').hidden = true
    $('metal-status').classList.remove('problem')
    try {
      const result = await invoke<{ device: string; summary: string }>('mac_metal')
      metal = result.summary
      $('metal-status').textContent = 'Transfers, drawing and texture sampling passed on ' + result.device + '.'
    } catch (error) {
      $('metal-status').classList.add('problem')
      metal = String(error)
      $('metal-status').textContent = 'The Metal check failed. Open Results for details.'
    }
    $('results').hidden = false
    renderConsole()
  })
}

function saveProfile(options: Options) {
  if (!overview) throw new Error('Refresh to load the current settings.')
  return invoke<Overview>('mac_options', {
    options, previous: overview.options,
    expectedPackage: overview.locations.find(x => x.selection === 'package')?.path ?? null,
  })
}

function frameCap(frameRate: number | null) {
  const snapshot = overview
  if (!snapshot || !snapshot.shared_home || ![null, 30, 40, 60].includes(frameRate)) return
  void task('options', async () => {
    render(await saveProfile({ ...snapshot.options, frameRate }))
    $('saved').textContent = 'Frame cap saved for the next launch.'
  })
}

function saveOptions(baseline = false) {
  if (!overview) return
  const options: Options = {
    controls: {
      ...overview.options.controls,
      layout: select('controls-layout').value as Controls['layout'],
      throttle: Number(select('throttle').value) || null,
      aimSpeed: Number(select('aim-speed').value) || null,
      vehicleLook: Number(select('vehicle-look').value) || null,
      mapWheel: $<HTMLInputElement>('map-wheel').checked,
      fastSwipe: $<HTMLInputElement>('fast-swipe').checked,
      rawThread: $<HTMLInputElement>('raw-thread').checked,
      triggerKeys: $<HTMLInputElement>('trigger-keys').checked,
      flightMouse: $<HTMLInputElement>('flight-mouse').checked,
      menuF6: select('menu-key').value === 'f6',
      legacyWheel: !$<HTMLInputElement>('wheel-release').checked,
      padPoll: Number(select('pad-poll').value) || null,
      padWake: $<HTMLInputElement>('pad-wake').checked,
      deadzone: $<HTMLInputElement>('pad-deadzone').checked,
      hidePointer: $<HTMLInputElement>('pad-hide').checked,
      padMenu: $<HTMLInputElement>('pad-menu').checked,
    },
    backupBeforePlay: overview?.backup_override != null
      ? overview.options.backupBeforePlay : $<HTMLInputElement>('backup-before-play').checked,
    seriesS: select('console-model').value === 's',
    upscaler: select('upscaler').value as Options['upscaler'],
    frameRate: Number(select('rate').value) || null,
    language: select('language').value || null,
    intro: $<HTMLInputElement>('intro').checked,
    d3dMetal: select('backend').value === 'metal',
    sharedLimits: $<HTMLInputElement>('limits').checked,
    legacyMemory: !$<HTMLInputElement>('wine-memory').checked,
    legacyShaders: !$<HTMLInputElement>('wine-shaders').checked,
    legacyMesh: !$<HTMLInputElement>('metal-mesh').checked,
    legacyLink: !$<HTMLInputElement>('mesh-link').checked,
    legacyReplay: !$<HTMLInputElement>('mesh-replay').checked,
    legacyWeights: !$<HTMLInputElement>('mesh-weights').checked,
    legacyTriangle: !$<HTMLInputElement>('triangle-weights').checked,
    legacyViews: !$<HTMLInputElement>('metal-views').checked,
    legacyRgb32: !$<HTMLInputElement>('metal-rgb32').checked,
    legacyQueue: !$<HTMLInputElement>('metal-queue').checked,
    legacyIndex: !$<HTMLInputElement>('metal-index').checked,
    library: $<HTMLInputElement>('metal-library').checked,
    legacySplitUnknown: !$<HTMLInputElement>('metal-split-unknown').checked,
    tiles: $<HTMLInputElement>('metal-tiles').checked,
    legacyLockRecovery: !$<HTMLInputElement>('metal-lock-recovery').checked,
    legacyVolume: !$<HTMLInputElement>('metal-volume').checked,
    legacySize: !$<HTMLInputElement>('metal-size').checked,
    legacyOffsets: !$<HTMLInputElement>('metal-offsets').checked,
    legacyGradients: !$<HTMLInputElement>('metal-gradients').checked,
    legacyGather: !$<HTMLInputElement>('metal-gather').checked,
    lightCopy: $<HTMLInputElement>('metal-light-copy').checked,
    legacyAtomics: !$<HTMLInputElement>('metal-atomics').checked,
    legacyBallot: !$<HTMLInputElement>('metal-ballot').checked,
    umax: $<HTMLInputElement>('metal-umax').checked,
    legacyStores: !$<HTMLInputElement>('rosetta-stores').checked,
    applePads: $<HTMLInputElement>('apple-pads').checked,
    appleRumble: $<HTMLInputElement>('apple-rumble').checked,
    legacyReports: !$<HTMLInputElement>('wine-reports').checked,
    legacyMonitor: !$<HTMLInputElement>('wine-monitor').checked,
    stereoMix: $<HTMLInputElement>('stereo-mix').checked,
    legacyTls: !$<HTMLInputElement>('wine-tls').checked,
    legacyZero: !$<HTMLInputElement>('rosetta-zero').checked,
    legacyClwb: !$<HTMLInputElement>('rosetta-clwb').checked,
    splitWide: $<HTMLInputElement>('rosetta-wide').checked,
    legacyFocus: !$<HTMLInputElement>('rosetta-focus').checked,
    legacyKeys: !$<HTMLInputElement>('rosetta-keys').checked,
    legacyScroll: !$<HTMLInputElement>('rosetta-scroll').checked,
    legacyPressure: !$<HTMLInputElement>('apple-pressure').checked,
    legacyBudget: !$<HTMLInputElement>('apple-budget').checked,
    legacyOutput: !$<HTMLInputElement>('follow-output').checked,
    legacySpatialWait: !$<HTMLInputElement>('spatial-wait').checked,
    spatialRetry: $<HTMLInputElement>('spatial-retry').checked,
    cushion: $<HTMLInputElement>('pcm-cushion').checked,
    legacyAvx: !$<HTMLInputElement>('rosetta-avx').checked,
    legacyTranslator: !$<HTMLInputElement>('rosetta-translator').checked,
    resolution: select('resolution').value || null,
    borderless: select('window-mode').value ? select('window-mode').value === 'borderless' : null,
    rayTracing: select('rays').value || null,
    presentMax: (Number(select('present-max').value) || null) as Options['presentMax'],
    rayWalks: select('ray-walks').value as Options['rayWalks'],
  }
  if (baseline) Object.assign(options, { seriesS: true, resolution: '1280x720', frameRate: 30, rayTracing: 'off' })
  void task('options', async () => {
    render(await saveProfile(options))
    $('saved').textContent = $('mac-saved').textContent = baseline
      ? 'Saved Series S, 720p, 30 FPS and ray tracing off.'
      : 'Saved on this Mac for the next launch.'
  })
}

document.addEventListener('click', event => {
  const el = (event.target as Element).closest('button')
  if (!el || el.disabled) return
  const { page: next, select: pick, forget, folder } = el.dataset
  if (next === 'console' && source === 'frames' && !button('fps-monitor').hidden) source = 'wine'
  if (next) showPage(next as Page)
  if (pick || forget) changePath((pick || forget)!, !!forget)
  if (folder) void task('finder', () => invoke('mac_finder', { folder }))
  switch (el.id) {
    case 'profile-open':
      if (overview?.profiles_enabled) showPage('profiles')
      else search.jump('console-model')
      break
    case 'open-mac-setup': showPage('mac'); break
    case 'wine-devices': case 'wine-keyboard': case 'wine-mouse': case 'wine-controller': case 'wine-runtime':
    case 'metal-geometry': case 'metal-buffers': case 'metal-textures': case 'metal-images': case 'metal-cache':
    case 'settings-game': case 'settings-wine': case 'settings-rosetta': case 'settings-metal':
    case 'settings-appearance': case 'settings-folders': {
      const launcher = el.id === 'settings-folders' || el.id === 'settings-appearance'
      $('launch-heading').hidden = launcher
      $('saved').hidden = launcher
      for (const item of el.closest('.segments')!.querySelectorAll<HTMLButtonElement>('button')) {
        const active = item === el
        item.setAttribute('aria-pressed', String(active))
        $(item.getAttribute('aria-controls')!).hidden = !active
      }
      if (el.id === 'settings-folders') cachePanel.refresh()
      break
    }
    case 'refresh': case 'retry':
      if (page === 'profiles') profiles.refresh()
      else if (page === 'saves' && !session.running) saves.refresh()
      else void refresh()
      break
    case 'dismiss': $('notice').hidden = true; break
    case 'launch': start('play'); break
    case 'prepare-open': if (overview) preparation.show(overview.locations); break
    case 'prepare-cancel': preparation.dialog.close(); break
    case 'prepare-start': preparation.run(); break
    case 'check-imports': confirmImports(); break
    case 'preflight-start': checkImports(); break
    case 'preflight-cancel': preflightDialog.close(); break
    case 'baseline': saveOptions(true); break
    case 'check': {
      const kind = select('test-kind').value
      if (isTest(kind)) start(kind)
      break
    }
    case 'stop-test':
      void task('stop', async () => applyStatus(await invoke<Status>('mac_stop_test', { id: session.id })))
      break
    case 'prefix-new': confirmPrefix(); break
    case 'prefix-cancel': prefixDialog.close(); break
    case 'prefix-create': createPrefix(); break
    case 'rosetta': rosettaDialog.showModal(); break
    case 'rosetta-close': rosettaDialog.close(); break
    case 'rosetta-run': runRosetta(); break
    case 'metal': runMetal(); break
    case 'results': source = 'metal'; showPage('console'); break
    case 'metal-output': source = 'metal'; renderConsole(); break
    case 'wine-output': source = 'wine'; renderConsole(); break
    case 'fps-monitor': source = 'frames'; showPage('console'); break
    case 'frames-output-tab': source = 'frames'; renderConsole(); break
  }
})
$('backup-before-play').addEventListener('change', () => saveOptions())
$('options').addEventListener('change', () => saveOptions())
$('wine-options').addEventListener('change', () => saveOptions())
$('rosetta-options').addEventListener('change', () => saveOptions())
$('metal-options').addEventListener('change', () => saveOptions())
$('mac-options').addEventListener('change', () => saveOptions())
$('test-kind').addEventListener('change', controls)
$('follow').addEventListener('change', () => {
  if ($<HTMLInputElement>('follow').checked) $('output').scrollTop = $('output').scrollHeight
})

// These events also cover the native menu accelerators. Handling the same
// Command key combinations in the webview would open two pickers.
window.addEventListener('focus', () => { if (page === 'mac') display.moved() })
void listen<string>('mac-action', ({ payload }) => {
  if (runs.open || profiles.open || search.open || f10.open || checks.comparison.open || saves.confirming() || cachePanel.open || padViewer.open || preparation.dialog.open || preflightDialog.open || rosettaDialog.open || prefixDialog.open || about.open) return
  if (payload === 'search') search.show()
  if (payload === 'settings' || payload === 'console') showPage(payload)
  if (payload === 'screen' && page === 'mac') display.moved()
  if (payload === 'refresh') {
    if (page === 'profiles') profiles.refresh()
    else if (page === 'saves' && !session.running) saves.refresh()
    else void refresh()
  }
  if (payload === 'game') { showPage('play'); changePath('game') }
  if (payload === 'busy') notice('Quit the game or wait for the current operation to finish before closing Causeway.')
}).catch(notice)
void refresh()
