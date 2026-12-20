import { moveSelection, type CommandItem } from './command.ts'
import { macControls, macKeys, macResults } from './macos-index.ts'

export type Page = 'play' | 'profiles' | 'mac' | 'checks' | 'saves' | 'settings' | 'console'

const titles: Record<Page, string> = {
  play: 'Play', profiles: 'Profiles', mac: 'Mac setup', checks: 'Checks', saves: 'Saves', settings: 'Settings', console: 'Console',
}
const shortcuts: [string, string, string][] = [
  ['f10-open', 'In-game settings', 'F10 editor graphics controls menu'],
  ['settings-appearance', 'Appearance', 'colors palette theme Play screen Coast Lagoon Classic Compact'],
  ['pads-open', 'Test controllers', 'gamepad bluetooth Apple calibration vibration input'],
  ['checks-compare', 'Compare summaries', 'two Macs results reports differences'],
  ['prepare-open', 'Prepare shaders', 'DXIL compile warm cache pipelines'],
  ['manage-paths', 'Paths and tests', 'game folder package wine prefix check imports'],
  ['test-kind', 'Test the Windows layer', 'Wine startup loader audio files memory graphics'],
  ['metal', 'Check Metal', 'GPU drawing transfer hardware'],
  ['settings-folders', 'Folders', 'finder cache data logs backups'],
  ['rosetta', 'Check Rosetta', 'translation processor compatibility'],
  ['checks-run', 'Run checks', 'diagnostics report'],
  ['console-history', 'Session history', 'compare runs foreground FPS frame times'],
  ['frames-output-tab', 'Frames', 'monitor FPS performance'],
]
const el = (id: string) => document.getElementById(id)!

// Only navigate through the existing segmented tabs. Never invoke an action,
// toggle a setting or open a file picker on a search result.
function route(target: HTMLElement) {
  const page = target.closest('section')!.id as Page
  const tabs = Array.from(document.querySelectorAll<HTMLButtonElement>('#settings .segments [aria-controls]'))
    .filter(tab => tab === target || el(tab.getAttribute('aria-controls')!).contains(target))
  const section = [titles[page], ...tabs.map(tab => tab.textContent)].join(' › ')
  return { page, tabs, section }
}

function catalog(): CommandItem[] {
  const index: CommandItem[] = []
  for (const [id, title, keywords] of shortcuts) {
    const target = el(id)
    if (id === 'manage-paths' && el('play-home').hidden) continue
    if (target.hidden || (id === 'f10-open' && el('f10-actions').hidden)) continue
    index.push({ id, title, keywords, kind: 'action', subtitle: route(target).section })
  }
  for (const [id, title] of Object.entries(titles)) {
    if (id === 'profiles' && document.querySelector('[data-page=profiles][hidden]')) continue
    index.push({ id, title, keywords: 'go to page ' + (id === 'console' ? 'log output' : ''), kind: 'page', subtitle: 'Page' })
  }
  for (const id of Object.keys(macKeys)) {
    const field = el(id)
    const label = id === 'pads-settings' ? 'Tune controller' : document.querySelector(`label[for="${id}"]`)!.textContent!
    const value = field instanceof HTMLSelectElement ? field.selectedOptions[0]?.textContent ?? ''
      : field instanceof HTMLInputElement ? field.checked ? 'On' : 'Off' : ''
    const { section } = route(field)
    index.push(...macControls(id, label, section, value))
  }
  return index
}

export function setupSearch(showPage: (page: Page) => void) {
  const trigger = el('home-search')
  const dialog = el('search-panel') as HTMLDialogElement
  const input = el('search-query') as HTMLInputElement
  const list = el('search-results')
  let index: CommandItem[] = []
  let results: CommandItem[] = []
  let selected = -1

  function jump(id: string) {
    if (Object.hasOwn(titles, id)) return showPage(id as Page)
    const target = el(id)
    const { page, tabs } = route(target)
    showPage(page)
    if (!el('play-home').hidden && target.closest('#setup-tools,#path-controls')) el('manage-paths').click()
    if (target.id === 'f10-open') el('settings-game').click()
    for (const tab of tabs) tab.click()
    if (target.id === 'frames-output-tab') target.click()
    const row = target.closest<HTMLElement>('.row, .heading') ?? target
    const focus = target.matches(':disabled') ? row : target
    if (focus === row && !row.matches('button,select,input')) row.tabIndex = -1
    focus.focus({ preventScroll: true })
    row.scrollIntoView({ block: 'nearest' })
    row.classList.add('search-hit')
    focus.addEventListener('blur', () => row.classList.remove('search-hit'), { once: true })
  }

  function select(n: number) {
    selected = n
    Array.from(list.children).forEach((option, i) => option.setAttribute('aria-selected', String(n === i)))
    const item = list.children[n]
    if (!item) return input.removeAttribute('aria-activedescendant')
    input.setAttribute('aria-activedescendant', item.id)
    item.scrollIntoView({ block: 'nearest' })
  }

  function choose(n: number) {
    const result = results[n]
    if (!result || !dialog.open) return
    dialog.close()
    jump(result.id)
  }

  function render() {
    results = macResults(index, input.value)
    list.replaceChildren()
    results.forEach((item, i) => {
      const row = document.createElement('div')
      row.id = 'search-item-' + i
      row.setAttribute('role', 'option')
      const title = document.createElement('strong')
      title.textContent = item.title
      const detail = document.createElement('p')
      detail.textContent = [item.subtitle, item.switchName].filter(Boolean).join(' · ')
      row.append(title, detail)
      row.addEventListener('click', () => choose(i))
      list.append(row)
    })
    el('search-count').textContent = results.length ? `${results.length} shown` : 'No matching pages or settings'
    select(results.length ? 0 : -1)
  }

  function show() {
    if (trigger.hidden || document.querySelector('dialog[open]')) return
    index = catalog()
    input.value = ''
    dialog.showModal()
    input.focus()
    render()
  }

  trigger.addEventListener('click', show)
  el('search-close').addEventListener('click', () => dialog.close())
  input.addEventListener('input', render)
  input.addEventListener('keydown', event => {
    if (event.isComposing) return
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      select(moveSelection(selected, event.key === 'ArrowDown' ? 1 : -1, results.length))
    } else if (event.key === 'Enter') {
      event.preventDefault()
      if (!event.repeat) choose(selected)
    } else if (event.key === 'Escape') {
      event.preventDefault()
      dialog.close()
    }
  })

  return {
    show, jump,
    get open() { return dialog.open },
    enable(enabled: boolean) {
      trigger.hidden = !enabled
      if (!enabled) dialog.close()
    },
  }
}
