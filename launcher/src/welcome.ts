import { icons } from './icons'
import { HIGHLIGHTS, STORY_SECONDS, type Scene } from './onboarding'

// Illustrations, never readings or interactive controls. Keep the example
// distinct from live data and out of the accessibility tree.
export function preview(id: Scene): string {
  if (id === 'play') {
    return `<div class="welcome-demo welcome-search" aria-hidden="true">
      <div class="welcome-keys"><kbd>Ctrl</kbd><span>+</span><kbd>K</kbd></div>
      <div class="welcome-search-box">
        <div>${icons.search}<span>Frame generation</span></div>
        <div>${icons.monitor}<span>Frame generation</span>
          <svg class="welcome-star" viewBox="0 0 24 24"><path fill="currentColor" d="M12 1.2 15.4 8l7.6 1.1-5.5 5.4 1.3 7.6-6.8-3.6-6.8 3.6 1.3-7.6L1 9.1 8.6 8Z"/></svg>
        </div>
      </div>
    </div>`
  }
  if (id === 'monitor') {
    const points = Array.from({ length: 111 }, (_, i) => {
      const y = i === 74 ? 14 : i === 73 || i === 75 ? 68 : i === 32 ? 55 : 95 - (i * 31) % 15 - (i * 17) % 8
      return `${i === 0 ? 'M' : 'L'}${i * 4} ${y}`
    }).join('')
    return `<div class="welcome-demo welcome-graph" aria-hidden="true">
      <div><span>${icons.monitor} Frame time</span><small>Example</small></div>
      <svg viewBox="0 0 440 120">
        <path d="M0 15H440M0 54H440M0 93H440" stroke="#fff" stroke-opacity=".13" fill="none"/>
        <path class="welcome-trace" pathLength="1" d="${points}" stroke="#7ae4d0" stroke-linejoin="round" stroke-width="3" fill="none"/>
        <g class="welcome-spike"><path d="M296 14V114" stroke="#ff9d88" stroke-dasharray="4 4"/><circle cx="296" cy="14" r="6" fill="#ff9d88"/></g>
      </svg>
      <div class="welcome-hotkey"><kbd>F9</kbd><span>+</span><kbd>F9</kbd></div>
    </div>`
  }
  if (id === 'updates') {
    return `<div class="welcome-demo welcome-verify" aria-hidden="true">
      <svg viewBox="0 0 200 200" fill="none">
        <circle cx="100" cy="100" r="91" fill="#0d1938" fill-opacity=".75" stroke="#f3d3de" stroke-opacity=".25" stroke-width="5"/>
        <circle class="welcome-trace" cx="100" cy="100" r="91" pathLength="1" stroke-width="5" stroke="#7ae4d0" transform="rotate(-90 100 100)"/>
        <path class="welcome-tick" d="M59 101l27 27 54-57" stroke="white" pathLength="1" stroke-linejoin="round" stroke-linecap="round" stroke-width="10"/>
      </svg>
    </div>`
  }
  return ''
}

/** One progress strip owns the clock. Interacting with a card, switching
 * away or asking for reduced motion must never advance past a choice. */
export class WelcomeClock {
  private animation?: Animation
  private advance?: () => void
  private enabled = false
  private pause?: HTMLButtonElement
  private story = false

  start() {
    this.stop()
    this.enabled = !this.reduced()
    this.pause = document.querySelector<HTMLButtonElement>('[data-tour="pause"]') ?? undefined
    window.addEventListener('blur', this.sync)
    window.addEventListener('focus', this.sync)
    document.addEventListener('visibilitychange', this.sync)
    this.preference.addEventListener('change', this.motion)
  }

  private preference = window.matchMedia('(prefers-reduced-motion: reduce)')
  private reduced() {
    return this.preference.matches || document.documentElement.classList.contains('reduce-motion-root')
  }
  private motion = () => {
    if (this.reduced()) {
      this.enabled = false
      this.release()
    }
    // If the player turns motion back on while this page is visible,
    // keep it paused until Resume and give it a fresh progress strip.
    this.makeProgress()
    this.sync()
  }
  private sync = () => {
    const visible = !document.hidden && document.hasFocus()
    const paused = !this.enabled || !visible || this.reduced()
    if (this.pause) {
      this.pause.hidden = !this.story || this.reduced()
      this.pause.textContent = this.enabled ? 'Pause' : 'Resume'
      this.pause.setAttribute('aria-label', this.enabled ? 'Pause introduction' : 'Resume introduction')
    }
    document.getElementById('tour-drawer')?.classList.toggle('welcome-paused', paused)
    if (this.animation && this.animation.playState !== 'finished') {
      if (paused) this.animation.pause()
      else this.animation.play()
    }
  }
  private release() {
    if (this.animation) {
      this.animation.onfinish = null
      this.animation.cancel()
      this.animation = undefined
    }
  }

  page(index: number, next: () => void) {
    this.release()
    // Hold the final highlight. Never advance into setup or start a game.
    this.story = index < HIGHLIGHTS.length - 1
    this.advance = this.story ? next : undefined
    this.makeProgress()
    this.sync()
  }

  private makeProgress() {
    const next = this.advance
    if (!next || this.animation || this.reduced()) return
    const bar = document.querySelector<HTMLElement>('.welcome-progress [aria-current="step"] i')
    if (bar) {
      const a = bar.animate([{ transform: 'scaleX(0)' }, { transform: 'scaleX(1)' }],
        { duration: STORY_SECONDS * 1000, fill: 'both' })
      this.animation = a
      a.onfinish = () => {
        if (this.animation !== a) return
        if (this.enabled && !document.hidden && document.hasFocus() && !this.reduced()) next()
        else {
          a.currentTime = 0
          this.sync()
        }
      }
    }
  }

  manual() {
    this.enabled = false
    this.sync()
  }

  toggle() {
    this.enabled = !this.enabled
    this.sync()
  }

  stop() {
    this.release()
    this.advance = undefined
    window.removeEventListener('blur', this.sync)
    window.removeEventListener('focus', this.sync)
    document.removeEventListener('visibilitychange', this.sync)
    this.preference.removeEventListener('change', this.motion)
  }
}
