import { invoke } from '@tauri-apps/api/core'
import { openF10 } from './f10-editor'
import { menuLabel, type MenuChoice } from './f10-choices'
import './macos-f10.css'

type Task = (name: string, operation: () => Promise<void>) => Promise<void>
type Folder = { slot: string; revision: string }
type FileView = Folder & { rows: MenuChoice[]; fixed: Record<string, string> }

function explain(row: MenuChoice, value: string | null): string {
  if (!value || value === 'default' || value === 'off') return ''
  if (row.key === 'upscaler' && value === 'fsr') return 'Select a trusted FSR package under Settings → Game to enable its libraries.'
  if ((row.key === 'upscaler' || row.key === 'frame_generator') && value.startsWith('dlss')) {
    return 'DLSS requires NVIDIA hardware. This choice cannot enable DLSS on an Apple GPU.'
  }
  if (row.key === 'frame_generation') return 'This is a request. Verify the actual provider and rendered rate in Console.'
  if (row.key === 'ds_trigger_rumble' || row.key === 'ds_haptics') return 'The Apple gamepad connection supports ordinary vibration only.'
  return ''
}

export function setupF10(task: Task) {
  const actions = document.querySelector<HTMLElement>('#f10-actions')!
  const opener = document.querySelector<HTMLButtonElement>('#f10-open')!
  const undo = document.querySelector<HTMLButtonElement>('#f10-undo')!
  const result = document.querySelector<HTMLElement>('#f10-result')!
  const dialog = document.querySelector<HTMLDialogElement>('#f10-prompt')!
  const slot = document.querySelector<HTMLSelectElement>('#f10-slot')!
  let previous: Folder | null = null

  function ask(title: string, detail: string, label: string, slots: string[] = []): Promise<boolean> {
    dialog.querySelector('h2')!.textContent = title
    dialog.querySelector('p')!.textContent = detail
    const cancel = dialog.querySelector<HTMLButtonElement>('[value=cancel]')!
    const proceed = dialog.querySelector<HTMLButtonElement>('[value=continue]')!
    proceed.hidden = !label
    proceed.textContent = label
    cancel.textContent = label ? 'Cancel' : 'Done'
    slot.hidden = !slots.length
    slot.replaceChildren(...slots.map(name => new Option(name, name)))
    dialog.returnValue = ''
    return new Promise(resolve => {
      dialog.onclose = () => resolve(dialog.returnValue === 'continue')
      dialog.showModal()
    })
  }

  function edit(file: FileView) {
    const fixed = (name: string) => Object.hasOwn(file.fixed, name) ? file.fixed[name] : ''
    function locked(row: MenuChoice) {
      const value = row.variable && fixed(row.variable)
      if (!value) return ''
      if (row.key === 'pad_hides_cursor' && value === '1') return 'On'
      if (row.key === 'upscaler' && value === 'fsr') return 'FSR'
      return menuLabel(row.key, value)
    }
    return new Promise<void>((resolve, reject) => {
      let failure: unknown
      openF10({
        host: document.body,
        rows: file.rows,
        output: {
          cap: fixed('LARP_FRAME_RATE'), upscaler: fixed('LARP_UPSCALER'),
          multiplier: fixed('LARP_FRAME_GENERATION'), generator: fixed('LARP_FRAME_GENERATOR'), screen: null,
        },
        fallback: name => {
          const row = file.rows.find(row => row.variable === name)
          return row ? locked(row) : ''
        },
        fixed: locked,
        guidance: explain,
        saveProblem: () => failure instanceof Error ? failure.message : String(failure ?? ''),
        save: async changes => {
          try {
            const request = { kind: 'save', slot: file.slot, revision: file.revision, changes }
            const receipt = await invoke<Folder>('mac_f10', { request })
            previous = { slot: receipt.slot, revision: receipt.revision }
            result.textContent = 'F10 changes saved'
            return true
          } catch (error) {
            failure = error
            return false
          }
        },
        closed: () => failure ? reject(failure) : resolve(),
      })
    })
  }

  opener.onclick = () => {
    void task('f10', async () => {
      const { slots } = await invoke<{ slots: string[] }>('mac_f10', { request: { kind: 'list' } })
      if (!slots.length) {
        await ask('No in-game settings yet', 'Start the game once, then close it. The next time you open this editor, it will look for settings.ini in your Mac data folder.', '')
        return
      }
      if (slots.length > 1 && !await ask('Choose a settings folder', 'More than one folder has in-game settings. Only the selected file will change.', 'Open', slots)) return
      const request = { kind: 'open', slot: slots.length === 1 ? slots[0] : slot.value }
      await edit(await invoke<FileView>('mac_f10', { request }))
    }).then(() => opener.focus())
  }
  undo.onclick = () => {
    void task('f10', async () => {
      if (!previous || !await ask('Undo F10 changes?', 'Restore the file from before your last edit. Causeway keeps a backup of your current settings and stops if either file changed.', 'Undo')) return
      await invoke('mac_f10', { request: { kind: 'undo', ...previous } })
      previous = null
      result.textContent = 'Previous settings restored'
    }).then(() => (previous ? undo : opener).focus())
  }
  return {
    controls(enabled: boolean, busy: boolean) {
      actions.hidden = !enabled
      undo.hidden = !previous
      undo.disabled = opener.disabled = !enabled || busy
    },
    get open() { return dialog.open || !!document.querySelector('.f10-editor[open]') },
  }
}
