export type Preparation = 'translate' | 'prepareUsed' | 'prepareAll'
export type Progress = { phase: string; done: number; total: number; seconds: number | null }

const modes: Record<Preparation, string> = {
  translate: 'Start here before first play. Translate the available shaders without building pipelines.',
  prepareUsed: 'After playing, prepare pipelines used by draws and all recorded compute pipelines. Skip unchanged work.',
  prepareAll: 'Prepare every recorded pipeline, including those never drawn. This can take longer and use more space.',
}

function mode(value: string | null): value is Preparation {
  return value != null && Object.hasOwn(modes, value)
}

export function setupPreparation(start: (action: Preparation, paths: string[]) => void) {
  const dialog = document.querySelector<HTMLDialogElement>('#prepare-dialog')!
  const choice = document.querySelector<HTMLSelectElement>('#prepare-mode')!
  const confirm = document.querySelector<HTMLButtonElement>('#prepare-start')!
  const open = document.querySelector<HTMLButtonElement>('#prepare-open')!
  const bar = document.querySelector<HTMLProgressElement>('#prepare-progress')!
  let selection: string[] | undefined

  function detail() {
    if (mode(choice.value)) document.querySelector('#prepare-detail')!.textContent = modes[choice.value]
  }

  choice.addEventListener('change', detail)
  dialog.addEventListener('close', () => { selection = undefined })

  function show(locations: { selection: string; path: string | null }[]) {
    const folder = locations.find(row => row.selection === 'game')?.path
    if (open.disabled || !folder || dialog.open) return
    selection = locations.map(row => row.path ?? '')
    document.querySelector('#prepare-path')!.textContent = folder
    detail()
    dialog.showModal()
  }

  function run() {
    if (!dialog.open || confirm.disabled || !selection || !mode(choice.value)) return
    const paths = selection
    selection = undefined
    dialog.close()
    start(choice.value, paths)
  }

  function status(action: string | null, active: boolean, progress?: Progress | null) {
    const preparing = mode(action)
    document.querySelector('#stop-test')!.textContent = preparing ? 'Stop preparation' : 'Stop test'
    bar.hidden = !(preparing && active)
    if (bar.hidden) return ''
    if (!progress?.total) {
      bar.removeAttribute('value')
      return progress?.phase ?? 'Reading shader files…'
    }
    bar.max = progress.total
    bar.value = progress.done
    const time = progress.seconds == null || progress.seconds < 1 ? ''
      : progress.seconds < 60 ? ' · About ' + progress.seconds + ' s left'
      : ' · About ' + Math.ceil(progress.seconds / 60) + ' min left'
    return progress.phase + ' · ' + progress.done.toLocaleString() + ' of ' + progress.total.toLocaleString() + time
  }

  return {
    show, run, status, dialog,
    controls(disabled: boolean) {
      open.disabled = confirm.disabled = disabled
      open.title = disabled ? 'Choose all four paths and finish the current session first' : 'Prepare shaders in the selected Wine profile'
    },
  }
}
