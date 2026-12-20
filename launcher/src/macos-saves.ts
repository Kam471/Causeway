import { invoke } from '@tauri-apps/api/core'

type Backup = { id: string; slot: string; time: number; previous: boolean; automatic: boolean; files: number; bytes: number }
type Catalog = { slots: string[]; copies: Backup[]; message: string; incomplete: number }
type Operation = { kind: 'list' } | { kind: 'backup'; slot: string } | { kind: 'verify' | 'restore' | 'delete'; id: string }

const when = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'medium' })
function describe(copy: Backup) {
  return [when.format(copy.time), copy.slot, copy.previous ? 'Before restore' : copy.automatic ? 'Before Play' : 'Manual'].join(' · ')
}

function row(copy?: Backup) {
  const item = document.createElement('div')
  item.className = 'row'
  const text = document.createElement('div')
  text.className = 'detail'
  const label = document.createElement('strong')
  const description = document.createElement('p')
  text.append(label, description)
  item.append(text)
  if (!copy) {
    label.textContent = 'No backups yet'
    description.textContent = 'Back up your current saves before trying a different build.'
    return item
  }
  label.textContent = describe(copy)
  description.textContent = copy.files.toLocaleString() + (copy.files === 1 ? ' file' : ' files') +
    ' · ' + copy.bytes.toLocaleString() + ' bytes'
  for (const action of ['Verify', 'Restore', 'Delete']) {
    const button = document.createElement('button')
    button.textContent = action === 'Verify' ? action : action === 'Restore' ? 'Restore…' : 'Delete…'
    button.setAttribute('aria-label', action + ' ' + label.textContent)
    button.dataset.action = action
    button.dataset.id = copy.id
    if (action === 'Restore' && !copy.files) button.dataset.empty = 'true'
    item.append(button)
  }
  return item
}

export function setupSaves(task: (name: string, run: () => Promise<void>) => Promise<void>) {
  const el = (id: string) => document.getElementById(id)!
  const slot = el('save-slot') as HTMLSelectElement
  const list = el('backup-list')
  const status = el('save-status')
  const dialog = el('restore-dialog') as HTMLDialogElement
  const deleteDialog = el('delete-dialog') as HTMLDialogElement
  let copies: Backup[] = []
  let selected: Backup | undefined
  let deleting: Backup | undefined
  let busy = true
  let message = ''

  function controls(blocked: boolean, running: boolean) {
    busy = blocked
    slot.disabled = busy || slot.options.length <= 1
    for (const button of document.querySelectorAll<HTMLButtonElement>('#saves button')) {
      button.disabled = busy || (button.id === 'back-up' && !slot.value) || !!button.dataset.empty
    }
    status.textContent = running ? 'Wait for the layer test to finish or quit the game to manage saves.' : message
  }

  function update(request: Operation) {
    if (busy || dialog.open || deleteDialog.open) return
    void task('saves', async () => {
      status.textContent = { list: 'Checking folders…', backup: 'Copying and verifying…',
        verify: 'Verifying backup…', restore: 'Checking and restoring…', delete: 'Deleting backup copy…' }[request.kind]
      message = 'Refresh the list before trying again.'
      const data = await invoke<Catalog>('mac_saves', { request })
      const keep = slot.value
      slot.replaceChildren(...data.slots.map(value => new Option(value, value)))
      if (!data.slots.length) slot.add(new Option('None yet', ''))
      if (keep && data.slots.includes(keep)) slot.value = keep
      el('save-help').textContent = data.slots.length ? 'Back up after closing the game.' : 'Your first local save folder will appear here.'
      copies = data.copies
      list.replaceChildren(...(copies.length ? copies.map(row) : [row()]))
      el('save-warning').hidden = !data.incomplete
      el('save-warning').textContent = data.incomplete ?
        'Some copies are incomplete. Keep them in Finder for recovery, including hidden .pending- folders.' : ''
      message = data.message
    })
  }

  const refresh = () => update({ kind: 'list' })
  el('reload-saves').onclick = refresh
  el('back-up').onclick = () => update({ kind: 'backup', slot: slot.value })
  list.onclick = event => {
    const button = (event.target as Element).closest('button')
    if (!button || button.disabled || busy) return
    const item = copies.find(c => c.id === button.dataset.id)
    if (!item) return
    if (button.dataset.action === 'Verify') return update({ kind: 'verify', id: item.id })
    if (button.dataset.action === 'Delete') {
      deleting = item
      el('delete-detail').textContent = describe(item)
      deleteDialog.showModal()
      return
    }
    selected = item
    el('restore-detail').textContent = describe(item)
    dialog.showModal()
  }
  el('restore-cancel').onclick = () => dialog.close()
  dialog.onclose = () => { selected = undefined }
  el('restore-confirm').onclick = () => {
    const copy = selected
    dialog.close()
    if (copy) update({ kind: 'restore', id: copy.id })
  }
  el('delete-cancel').onclick = () => deleteDialog.close()
  deleteDialog.onclose = () => { deleting = undefined }
  el('delete-confirm').onclick = () => {
    const copy = deleting
    deleteDialog.close()
    if (copy) update({ kind: 'delete', id: copy.id })
  }
  return {
    controls, refresh,
    close: () => { dialog.close(); deleteDialog.close() },
    confirming: () => dialog.open || deleteDialog.open,
  }
}
