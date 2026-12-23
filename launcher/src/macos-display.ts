import { invoke } from '@tauri-apps/api/core'

type Screen = { width: number; height: number; scale: number; fit: string | null }

// The backend provides the layer's actual output modes and the backing
// pixels of the window's current monitor. Moving the launcher may change
// a label. It must never write the profile or alter the selected value.
export function setupDisplay(select: HTMLSelectElement, note: HTMLElement) {
  const size = (mode: string) => mode.replace('x', ' × ')
  let current: Screen | null = null
  let pending = 0
  let timer = 0

  function describe() {
    for (const option of select.options) {
      if (option.value) option.text = size(option.value) + (current?.fit === option.value ? ' · Fit' : '')
    }
    if (!current) {
      note.textContent = 'Choose the output size for the next launch.'
      return
    }
    const { width, height, scale, fit } = current
    const screen = `${width} × ${height} pixels at ${scale}×`
    if (select.value) {
      const [w, h] = select.value.split('x').map(Number)
      if (w > width || h > height) {
        note.textContent = screen + '. This size exceeds the current display.'
        return
      }
    }
    note.textContent = screen + (fit ? '. Fit marks a supported size for this screen.' : '. No listed size fits.')
  }

  function render(values: string[], selected: string | null) {
    const categories = ['16:9', '16:10', 'Ultrawide'].map(label => {
      const group = document.createElement('optgroup')
      group.label = label
      return group
    })
    const width = (s: string) => Number(s.split('x')[0])
    const bySize = (a: string, b: string) => width(a) - width(b)
      || Number(a.split('x')[1]) - Number(b.split('x')[1])
    for (const mode of [...values].sort(bySize)) {
      const [w, h] = mode.split('x').map(Number)
      const index = w * 9 === h * 16 ? 0 : w * 10 === h * 16 ? 1 : 2
      categories[index].append(new Option(size(mode), mode))
    }
    select.replaceChildren(new Option('In-game setting', ''), ...categories.filter(g => g.childElementCount))
    select.value = selected ?? ''
    describe()
  }

  async function refresh() {
    window.clearTimeout(timer)
    const request = ++pending
    const result = await invoke<Screen | null>('mac_screen').catch(() => null)
    if (request !== pending) return
    current = result
    describe()
  }

  function moved() {
    pending++
    window.clearTimeout(timer)
    timer = window.setTimeout(refresh, 180)
  }

  return { render, refresh, moved }
}
