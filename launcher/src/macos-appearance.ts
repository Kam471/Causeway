import { coastArt } from './coast.ts'
import { PALETTE_PRESETS, THEME_TOKENS, type PalettePreset } from './palette.ts'
import { artFor, LOOK_KEY, lookPicker, playLook } from './play-look.ts'

const THEME_KEY = 'causeway.macTheme'

export function macTheme(raw: string | null): PalettePreset | null {
  if (raw === 'system') return null
  return PALETTE_PRESETS.find(preset => preset.id === raw) ?? PALETTE_PRESETS[0]
}

function read(key: string) {
  try { return localStorage.getItem(key) } catch { return null }
}

// The host supplies only the feature toggle. Never open a profile or start
// Wine to change the launcher theme. WebKit can deny persistent storage.
export function setupAppearance() {
  const root = document.documentElement
  const palettes = document.getElementById('palettes')!
  const looks = document.getElementById('play-looks')!
  const tab = document.getElementById('settings-appearance')!
  const image = document.getElementById('coast') as HTMLImageElement
  const mark = document.getElementById('brand-mark')!
  const status = document.getElementById('appearance-result')!
  let enabled: boolean | undefined
  let theme = macTheme(read(THEME_KEY))
  let look = playLook(read(LOOK_KEY))

  function render() {
    const current = enabled ? theme : null
    const design = enabled ? look : 'classic'
    root.toggleAttribute('data-home', !!enabled)
    if (enabled) root.dataset.look = design
    else delete root.dataset.look
    if (current) root.dataset.theme = current.id
    else delete root.dataset.theme
    root.style.colorScheme = current?.scheme ?? ''
    for (const { key } of THEME_TOKENS) {
      if (current) root.style.setProperty('--' + key, current.tokens[key])
      else root.style.removeProperty('--' + key)
    }
    const art = artFor(design, coastArt)
    image.hidden = !art
    if (!art) image.removeAttribute('src')
    else if (image.getAttribute('src') !== art) image.src = art
    tab.hidden = mark.hidden = !enabled
    if (!enabled) {
      if (tab.getAttribute('aria-pressed') === 'true') document.getElementById('settings-game')!.click()
      document.getElementById('play-title')!.textContent = 'Play'
      return
    }
    for (const el of palettes.querySelectorAll<HTMLButtonElement>('button')) {
      el.setAttribute('aria-pressed', String(el.dataset.palette === (theme?.id ?? 'system')))
    }
    for (const el of looks.querySelectorAll<HTMLButtonElement>('button')) {
      el.setAttribute('aria-pressed', String(el.dataset.lookChoice === look))
    }
  }

  function save() {
    render()
    try {
      localStorage.setItem(THEME_KEY, theme?.id ?? 'system')
      localStorage.setItem(LOOK_KEY, look)
      status.textContent = 'Saved for this launcher.'
    } catch {
      status.textContent = 'Local storage unavailable. These choices may reset when you quit.'
    }
  }

  function init() {
    for (const preset of [...PALETTE_PRESETS, null]) {
      const button = document.createElement('button')
      button.dataset.palette = preset?.id ?? 'system'
      const preview = document.createElement('span')
      preview.setAttribute('aria-hidden', 'true')
      if (preset) {
        const { bg, surface, accent, fg } = preset.tokens
        preview.style.background = `linear-gradient(100deg, ${bg} 34%, ${surface} 34% 61%, ${fg} 61% 77%, ${accent} 77%)`
        button.title = preset.tagline
      } else button.title = 'Follow the Mac light or dark appearance'
      button.append(preview, preset?.name ?? 'Follow macOS')
      button.addEventListener('click', () => { theme = preset; save() })
      palettes.append(button)
    }
    looks.innerHTML = lookPicker(look, coastArt)
    looks.addEventListener('click', e => {
      const button = (e.target as Element).closest<HTMLButtonElement>('[data-look-choice]')
      if (!button) return
      look = playLook(button.dataset.lookChoice ?? null)
      save()
    })
    document.getElementById('appearance-reset')!.addEventListener('click', () => {
      theme = macTheme(null)
      look = playLook(null)
      save()
    })
  }

  return {
    enable(on: boolean) {
      if (enabled === on) return
      if (on && !palettes.children.length) init()
      enabled = on
      render()
    },
  }
}
