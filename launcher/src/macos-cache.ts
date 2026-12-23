import { invoke } from '@tauri-apps/api/core'

export type CacheInfo = { label: string; bytes: number; files: number; special: number }
export type CacheCleared = { info: CacheInfo; message: string }

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  if (bytes < 1024) return `${Math.round(bytes)} B`
  const units = ['KiB', 'MiB', 'GiB', 'TiB']
  let value = bytes / 1024
  let unit = 0
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024
    unit++
  }
  return `${value >= 100 ? value.toFixed(0) : value >= 10 ? value.toFixed(1) : value.toFixed(2)} ${units[unit]}`
}

export function cacheClearable(info: CacheInfo): boolean {
  return info.special === 0 && info.files > 0
}

export function cacheDetail(info: CacheInfo): string {
  if (info.files === 0 && info.bytes === 0 && info.special === 0) {
    return 'No compiled shaders cached for this profile.'
  }
  const items = info.files === 1 ? '1 file' : `${info.files} files`
  const base = `${formatBytes(info.bytes)} in ${items}. Clearing rebuilds shaders on the next run.`
  if (info.special === 0) return base
  const extra = info.special === 1 ? '1 other item' : `${info.special} other items`
  return `${base} ${extra} and any links must be removed in Finder before clearing.`
}

export function cacheDialogNote(info: CacheInfo): string {
  if (info.special > 0) {
    return 'This cache contains a link or special file. Remove it in Finder instead. Nothing was changed.'
  }
  if (!cacheClearable(info)) return 'The shader cache is already empty.'
  return `This removes ${formatBytes(info.bytes)} of compiled shaders from the ${info.label} cache. The next run compiles shaders again. Game saves and settings stay in place.`
}

export function setupCache() {
  const el = (id: string) => document.getElementById(id)!
  const dialog = el('cache-dialog') as HTMLDialogElement
  const clear = el('cache-clear') as HTMLButtonElement
  const refresh = el('cache-refresh') as HTMLButtonElement
  const confirm = el('cache-confirm') as HTMLButtonElement
  const cancel = el('cache-cancel') as HTMLButtonElement
  const status = el('cache-dialog-status')
  const message = el('cache-message')
  let info: CacheInfo | undefined
  let state: 'loading' | 'ready' | 'failed' = 'loading'
  let locked = false
  let loading = false
  let clearing = false

  function paint() {
    el('cache-title').textContent = info ? `${info.label} shader cache` : 'Shader cache'
    el('cache-detail').textContent = state === 'loading' ? 'Checking the selected profile…'
      : state === 'failed' || !info ? 'Cache details are unavailable. Try Check again.'
      : cacheDetail(info)
    refresh.disabled = locked || loading || clearing
    clear.disabled = locked || loading || clearing || state !== 'ready' || !info || !cacheClearable(info)
    el('cache-dialog-note').textContent = info ? cacheDialogNote(info) : ''
    confirm.disabled = locked || loading || clearing || !info || !cacheClearable(info)
    cancel.disabled = clearing
    confirm.textContent = clearing ? 'Clearing…' : 'Clear cache'
  }

  // Reading the cache size never locks the rest of the launcher. A slow disk
  // must not stop the user from moving to another setting while it loads.
  async function reload() {
    if (locked || loading || clearing) return
    loading = true
    state = 'loading'
    message.textContent = ''
    paint()
    try {
      info = await invoke<CacheInfo>('mac_cache_info')
      state = 'ready'
    } catch {
      state = 'failed'
    } finally {
      loading = false
      paint()
    }
  }

  clear.addEventListener('click', () => {
    if (locked || loading || clearing || !info || !cacheClearable(info) || dialog.open) return
    status.textContent = ''
    dialog.returnValue = ''
    dialog.showModal()
  })
  cancel.addEventListener('click', () => dialog.close('cancel'))
  dialog.addEventListener('close', () => { status.textContent = '' })
  refresh.addEventListener('click', () => { void reload() })
  confirm.addEventListener('click', () => {
    if (locked || loading || clearing || !info || !cacheClearable(info)) return
    clearing = true
    status.textContent = 'Clearing the shader cache…'
    paint()
    void (async () => {
      try {
        const result = await invoke<CacheCleared>('mac_cache_clear')
        info = result.info
        state = 'ready'
        message.textContent = result.message
        dialog.close('done')
      } catch (error) {
        status.textContent = String(error instanceof Error ? error.message : error)
        message.textContent = 'Could not clear the shader cache.'
      } finally {
        clearing = false
        paint()
      }
    })()
  })
  paint()

  return {
    refresh() { void reload() },
    controls(busy: boolean) {
      locked = busy
      paint()
    },
    get open() { return dialog.open || clearing },
  }
}
