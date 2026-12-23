import { invoke } from '@tauri-apps/api/core'
import { copyName } from './profile-name.ts'
import { macChanges } from './macos-profile-data.ts'
import type { Options, Overview } from './macos.ts'
import './macos-profiles.css'

type Entry = { name: string; options: Options }
type Catalog = { revision: string; entries: Entry[]; overview: Overview }
type Edit = { kind: 'save' | 'rename' | 'duplicate' | 'replace' | 'delete' | 'apply'; name: string; to?: string }
type Task = (name: string, operation: () => Promise<void>) => Promise<void>

const el = (id: string) => document.getElementById(id)!
const button = (id: string) => el(id) as HTMLButtonElement

function label(id: string) {
  if (id === 'tune') return 'Controller dead zones'
  return document.querySelector(`label[for="${id}"]`)?.textContent ?? id
}

function shown(id: string, value: string) {
  const menu = el(id)
  if (menu instanceof HTMLSelectElement) {
    const choice = Array.from(menu.options).find(opt => opt.value === value)
    if (choice) return choice.text
  }
  return value || 'Default'
}

function identity(overview: Overview) {
  return JSON.stringify([overview.locations.map(row => row.path), overview.options])
}

export function setupProfiles(task: Task, render: (s: Overview) => void, save: (o: Options) => Promise<Overview>,
  trial: (choice: { name: string; expected: string }) => void) {
  const dialog = el('profile-dialog') as HTMLDialogElement
  const picker = el('profile-picker') as HTMLSelectElement
  const name = el('profile-name') as HTMLInputElement
  const status = el('profile-status')
  const review = el('profile-review')
  const detail = el('profile-differences')
  const rows = el('profile-rows')
  const confirm = button('profile-confirm')
  let catalog: Catalog | undefined
  let undo: { previous: Options; applied: string } | undefined
  let busy = false
  const selected = () => catalog?.entries.find(p => p.name === picker.value)

  function controls(locked: boolean, overview?: Overview) {
    busy = locked
    const enabled = !busy && !!overview?.profiles_enabled
    if (undo && overview && undo.applied !== identity(overview)) undo = undefined
    button('profiles-reload').disabled = !enabled
    button('profiles-new').disabled = !enabled || !catalog || catalog.entries.length >= 24
    button('profiles-export').disabled = !enabled || !catalog || !catalog.entries.length
    button('profiles-import').disabled = !enabled || !catalog
    button('profile-undo').hidden = !undo
    button('profile-undo').disabled = !enabled
    picker.disabled = !enabled || !catalog
    button('profile-duplicate').disabled = button('profiles-new').disabled
    button('profile-delete').disabled = button('profile-rename').disabled = picker.disabled
    button('profile-apply').disabled = button('profile-replace').disabled = picker.disabled || !rows.childElementCount
    const ready = overview?.locations.length === 4 && overview.locations.every(row => row.path && !row.problem)
    button('profile-try').disabled = !ready || button('profile-apply').disabled
    button('profile-try').title = ready ? 'Play once with the saved settings' : 'Finish the setup on Play first'
  }

  function compare() {
    const entry = selected()
    if (!entry || !catalog) return
    const changes = macChanges(catalog.overview.options, entry.options)
    detail.scrollTop = 0
    rows.replaceChildren()
    for (const change of changes) {
      const tr = document.createElement('tr')
      const th = document.createElement('th')
      th.scope = 'row'
      th.textContent = label(change.id)
      tr.append(th)
      for (const value of [change.before, change.after]) {
        const td = document.createElement('td')
        td.textContent = shown(change.id, value)
        tr.append(td)
      }
      rows.append(tr)
    }
    el('profile-equal').hidden = !!changes.length
    detail.querySelector('table')!.hidden = !changes.length
    el('profile-count').textContent = changes.length === 1 ? '1 change' : changes.length + ' changes'
    controls(busy, catalog.overview)
  }

  function show(next: Catalog, keep: string, message = '') {
    catalog = next
    const { entries, overview } = next
    render(overview)
    picker.replaceChildren(...entries.map(p => new Option(p.name, p.name)))
    picker.value = entries.find(p => p.name === keep)?.name ?? overview.active_profile ?? entries[0]?.name ?? ''
    review.hidden = !entries.length
    el('profiles-empty').hidden = !!entries.length
    compare()
    status.textContent = message || (entries.length === 24 ? 'All 24 profiles are in use.' : '')
  }

  async function load(edit?: Edit, message = '') {
    const previous = catalog
    const keep = edit?.to ?? edit?.name ?? picker.value
    const request = edit ? { kind: 'change', expected: previous?.revision, operation: edit } : { kind: 'list' }
    catalog = undefined
    status.textContent = edit ? 'Saving…' : 'Loading profiles…'
    let next: Catalog
    try {
      next = await invoke<Catalog>('mac_profiles', { request })
    } catch (error) {
      review.hidden = el('profiles-empty').hidden = true
      status.textContent = 'Reload profiles to continue.'
      throw error
    }
    if (edit?.kind === 'apply' && previous) {
      undo = { previous: previous.overview.options, applied: identity(next.overview) }
    }
    show(next, keep, message)
  }

  function transfer(kind: 'export' | 'import') {
    if (busy || !catalog || dialog.open) return
    if (kind === 'export' && !catalog.entries.length) return
    void task('profiles', async () => {
      status.textContent = kind === 'export' ? 'Opening the export dialog…' : 'Choose a profile export to import…'
      try {
        if (kind === 'export') {
          const result = await invoke<{ saved: boolean; count: number }>('mac_profiles_export')
          status.textContent = !result.saved ? 'Export cancelled.'
            : result.count === 1 ? 'Exported 1 profile.' : `Exported ${result.count} profiles.`
          return
        }
        const expected = catalog!.revision
        const outcome = await invoke<{ catalog: Catalog; added: number; skipped: number } | null>('mac_profiles_import', { expected })
        if (!outcome) { status.textContent = 'Import cancelled.'; return }
        const added = outcome.added === 1 ? 'Imported 1 profile.'
          : outcome.added ? `Imported ${outcome.added} profiles.` : 'No new profiles.'
        const skipped = outcome.skipped === 0 ? ''
          : outcome.skipped === 1 ? ' 1 already matched.' : ` ${outcome.skipped} already matched.`
        show(outcome.catalog, picker.value, added + skipped)
      } catch (error) {
        status.textContent = kind === 'export' ? 'Export failed.' : 'Import failed.'
        throw error
      }
    })
  }

  function refresh() {
    if (busy) {
      review.hidden = el('profiles-empty').hidden = true
      status.textContent = 'Finish the current operation, then reload profiles.'
      return
    }
    void task('profiles', () => load())
  }

  function ask(kind: Exclude<Edit['kind'], 'apply'> | 'trial') {
    if (!catalog || busy || dialog.open) return
    const entry = selected()
    if (kind !== 'save' && !entry) return
    const old = entry?.name ?? ''
    const quoted = '“' + old + '”'
    const data = {
      save: ['Save current settings', 'Give this configuration a name for this Mac.', 'Save', 'Profile saved.'],
      duplicate: ['Duplicate profile', 'Name your copy of ' + quoted + '.', 'Duplicate', 'Profile duplicated.'],
      rename: ['Rename profile', 'Choose a new name for ' + quoted + '.', 'Rename', 'Profile renamed.'],
      trial: ['Play once?', 'Start Wine with ' + quoted + ' for this launch only? Your current launcher settings and backup choice stay in place. The game can still change saves and its own settings.', 'Play once'],
      delete: ['Delete profile?', 'Remove ' + quoted + ' from this Mac? Your current settings and saves will stay in place.', 'Delete', 'Profile deleted.'],
      replace: ['Replace profile?', 'Overwrite ' + quoted + ' with the current settings? This replaces the saved choices shown in the review.', 'Replace', 'Profile replaced.'],
    }[kind]
    const entries = catalog.entries
    el('profile-dialog-title').textContent = data[0]
    el('profile-question').textContent = data[1]
    confirm.textContent = data[2]
    const expected = catalog.revision
    name.hidden = kind === 'delete' || kind === 'replace' || kind === 'trial'
    name.value = kind === 'rename' ? old : kind === 'duplicate' ? copyName(old, entries) : ''
    function validate() {
      const text = name.value.trim()
      const duplicate = !name.hidden && entries.some(p => (kind !== 'rename' || p.name !== old)
        && p.name.toLowerCase() === text.toLowerCase())
      el('profile-warning').textContent = duplicate ? 'Choose a different name.' : ''
      confirm.disabled = !name.hidden && (!text || duplicate || (kind === 'rename' && text === old))
    }
    name.oninput = validate
    validate()
    dialog.returnValue = ''
    dialog.onclose = () => {
      if (dialog.returnValue !== 'confirm' || confirm.disabled || busy) return
      if (kind === 'trial') {
        if (!button('profile-try').disabled) trial({ name: old, expected })
        return
      }
      const next = name.value.trim()
      const edit: Edit = { kind, name: kind === 'save' ? next : old }
      if (kind === 'duplicate' || kind === 'rename') edit.to = next
      void task('profiles', () => load(edit, data[3]))
    }
    dialog.showModal()
    if (name.hidden) button('profile-cancel').focus()
    else { name.focus(); name.select() }
  }

  picker.onchange = () => { status.textContent = ''; compare() }
  button('profiles-reload').onclick = refresh
  button('profiles-export').onclick = () => transfer('export')
  button('profiles-import').onclick = () => transfer('import')
  button('profile-try').onclick = () => ask('trial')
  button('profiles-new').onclick = () => ask('save')
  for (const kind of ['rename', 'duplicate', 'replace', 'delete'] as const) {
    button('profile-' + kind).onclick = () => ask(kind)
  }
  button('profile-cancel').onclick = () => dialog.close('cancel')
  button('profile-apply').onclick = () => {
    const entry = selected()
    if (!entry || busy) return
    void task('profiles', () => load({ kind: 'apply', name: entry.name }, 'Profile applied for the next launch.'))
  }
  button('profile-undo').onclick = () => {
    const pending = undo
    if (!pending || busy) return
    void task('profiles', async () => {
      render(await save(pending.previous))
      undo = undefined
      await load(undefined, 'Previous settings restored.')
    })
  }

  return { refresh, controls, get open() { return dialog.open } }
}
