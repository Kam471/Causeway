import { invoke } from '@tauri-apps/api/core'
import { comparison, type Comparison, type Row } from '../../tools/macos/comparison.mjs'
import './macos-compare.css'

const el = (id: string) => document.getElementById('compare-' + id)!
const button = (id: string) => el(id) as HTMLButtonElement
type Side = 'a' | 'b'
type Summary = { value: unknown, name: string }

function read(json: string): Summary {
  const value: unknown = JSON.parse(json)
  // Validate a file before replacing a selection. Even the chip name in
  // the chooser comes from the same allowlist as the comparison table.
  const { rows } = comparison(value, value)
  const chip = rows.find(row => row.label === 'Chip')?.left
  const revision = rows.find(row => row.label === 'Source revision')?.left
  return { value, name: chip || revision || 'Summary loaded' }
}

function append(body: DocumentFragment, row: Row, group: string) {
  if (group !== row.group) {
    const tr = document.createElement('tr')
    const th = document.createElement('th')
    th.className = 'compare-section'
    th.colSpan = 3
    th.textContent = row.group
    tr.append(th)
    body.append(tr)
  }
  const tr = document.createElement('tr')
  tr.toggleAttribute('data-different', row.left !== row.right)
  const th = document.createElement('th')
  th.scope = 'row'
  th.textContent = row.label
  tr.append(th)
  for (const value of [row.left, row.right]) {
    const cell = document.createElement('td')
    cell.textContent = value
    if (value === 'pass' || value === 'fail') cell.dataset.result = value
    tr.append(cell)
  }
  body.append(tr)
}

export function setupComparison(open: HTMLButtonElement, latest: () => number | null) {
  const dialog = el('dialog') as HTMLDialogElement
  const notes = el('notes') as HTMLDetailsElement
  const search = el('search') as HTMLInputElement
  const filters = Array.from(dialog.querySelectorAll<HTMLButtonElement>('[data-compare]'))
  const files: Partial<Record<Side, Summary>> = {}
  let result: Comparison | undefined
  let filter = 'all'
  let request = 0

  function render() {
    for (const btn of filters) btn.setAttribute('aria-pressed', String(btn.dataset.compare === filter))
    const query = search.value.trim().toLowerCase()
    const body = document.createDocumentFragment()
    let group = ''
    let matched = 0
    for (const row of result?.rows ?? []) {
      if (filter === 'different' && row.left === row.right) continue
      if (filter === 'failed' && row.left !== 'fail' && row.right !== 'fail') continue
      if (query && ![row.group, row.label, row.left, row.right].some(v => v.toLowerCase().includes(query))) continue
      append(body, row, group)
      group = row.group
      matched++
    }
    el('rows').replaceChildren(body)
    el('none').hidden = matched > 0
    el('count').textContent = result ? matched + ' of ' + result.rows.length + ' results' : ''
    el('scroll').scrollTop = 0
  }

  function refresh() {
    const { a, b } = files
    result = a && b ? comparison(a.value, b.value) : undefined
    el('name-a').textContent = a?.name ?? 'No summary'
    el('name-b').textContent = b?.name ?? 'No summary'
    el('panel').hidden = !result
    el('empty').hidden = !!result
    el('empty').textContent = a ? 'Choose Mac B to compare with Mac A.'
      : b ? 'Choose Mac A to compare with Mac B.' : 'Choose a summary for each column to see results side by side.'
    notes.open = false
    const messages = result ? [...result.notes, ...result.footer] : []
    el('warnings').replaceChildren(...messages.map(text => {
      const p = document.createElement('p')
      p.textContent = text
      return p
    }))
    // The missing-value note always appears. Surface any setup differences.
    const warnings = (result?.notes.length ?? 1) - 1
    notes.querySelector('summary')!.textContent = warnings
      ? 'Comparison notes · ' + warnings + (warnings === 1 ? ' setup warning' : ' setup warnings')
      : 'Comparison notes'
    render()
  }

  function busy(active: boolean) {
    button('a').disabled = button('b').disabled = active
    button('swap').disabled = active || !result
  }

  async function choose(side: Side, current: number | null = null) {
    const id = ++request
    el('error').hidden = true
    busy(true)
    try {
      const json = await invoke<string | null>('mac_read_summary', { current })
      if (!json || id !== request || !dialog.open) return
      files[side] = read(json)
      refresh()
    } catch {
      if (id !== request || !dialog.open) return
      el('error').textContent = 'Could not open Mac ' + side.toUpperCase() + '. Choose a regular Causeway summary.json up to 128 KiB.'
      el('error').hidden = false
    } finally {
      if (id === request) busy(false)
    }
  }

  open.addEventListener('click', () => {
    const current = latest()
    dialog.showModal()
    if (current !== null) void choose('a', current)
    else button('a').focus()
  })
  button('done').addEventListener('click', () => dialog.close())
  dialog.addEventListener('close', () => {
    request++
    delete files.a
    delete files.b
    filter = 'all'
    search.value = ''
    el('error').hidden = true
    refresh()
    busy(false)
  })
  button('a').addEventListener('click', () => void choose('a'))
  button('b').addEventListener('click', () => void choose('b'))
  button('swap').addEventListener('click', () => {
    const { a, b } = files
    if (!a || !b) return
    files.a = b
    files.b = a
    el('error').hidden = true
    refresh()
  })
  for (const btn of filters) btn.addEventListener('click', () => {
    filter = btn.dataset.compare!
    render()
  })
  search.addEventListener('input', render)
  return dialog
}
