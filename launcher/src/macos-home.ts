import type { Overview, Status } from './macos'
import { shortcutIcon } from './play-look'

const el = (id: string) => document.getElementById(id)!
const button = (id: string) => el(id) as HTMLButtonElement

export function setupHome(jump: (id: string) => void, saveCap: (fps: number | null) => void) {
  const home = el('play-home')
  const capButtons = home.querySelectorAll<HTMLButtonElement>('[data-cap]')
  let ready = false

  function view(open: boolean) {
    home.hidden = !ready || open
    button('launch').setAttribute('aria-describedby', home.hidden ? 'readiness' : 'home-note')
    el('setup-tools').hidden = el('path-controls').hidden = !home.hidden
    el('back-to-home').hidden = !ready
  }

  button('manage-paths').onclick = () => {
    view(true)
    button('back-to-home').focus()
  }
  button('back-to-home').onclick = () => {
    view(false)
    button('manage-paths').focus()
  }
  for (const item of home.querySelectorAll<HTMLButtonElement>('[data-jump]')) {
    const section = item.dataset.section
    if (section === 'graphics' || section === 'input') item.insertAdjacentHTML('afterbegin', shortcutIcon(section))
    item.onclick = () => jump(item.dataset.jump!)
  }
  button('home-f10').onclick = () => {
    jump('f10-open')
    button('f10-open').click()
  }
  button('home-prepare').onclick = () => button('prepare-open').click()
  for (const option of capButtons) {
    option.onclick = () => {
      if (!ready || option.getAttribute('aria-pressed') === 'true') return
      saveCap(Number(option.dataset.cap) || null)
    }
  }

  return {
    profile(snapshot: Overview) {
      const valid = snapshot.shared_home && snapshot.locations.length === 4
        && snapshot.locations.every(row => row.path && !row.problem)
      if (valid !== ready) {
        ready = valid
        const focus = document.activeElement
        view(false)
        if (focus?.closest('[hidden]')) el('play-title').focus()
      }
      if (!ready) return
      const { options } = snapshot
      const caption = snapshot.profiles_enabled ? snapshot.active_profile ?? 'Manage' : 'Edit'
      button('profile-open').textContent = caption
      button('profile-open').title = caption
      const version = snapshot.crossover ? 'CrossOver' : 'Wine'
      el('wine-profile').textContent = version + (options.d3dMetal ? ' · D3DMetal' : '')
      el('profile-summary').textContent = [
        options.seriesS ? 'Series S' : 'Series X', options.resolution?.replace('x', ' × ') ?? 'Game resolution',
        options.intro ? 'Show intro' : 'Skip intro',
      ].join(' · ')
      for (const item of capButtons) {
        item.setAttribute('aria-pressed', String(item.dataset.cap === String(options.frameRate ?? '')))
      }
      el('cap-note').textContent = options.frameRate
        ? (1000 / options.frameRate).toFixed(1) + ' ms target per rendered frame'
        : 'Use the in-game frame cap'
      el('home-backup').textContent = (snapshot.backup_override ?? options.backupBeforePlay)
        ? 'Back up before Play' : 'Manage local backups'
      el('home-f10').hidden = !snapshot.f10_enabled
    },

    controls(busy: boolean, session: Status, status: string) {
      if (!ready) return
      for (const option of capButtons) option.disabled = busy
      button('home-f10').disabled = button('f10-open').disabled
      button('home-prepare').disabled = button('prepare-open').disabled
      el('path-status').textContent = session.running ? 'Wine active' : 'Paths checked'
      el('home-note').textContent = busy ? status : 'Play through Wine is experimental.'
      el('session-note').textContent = session.running ? 'View live output'
        : session.action ? 'Review the last session' : 'Review the latest log'
    },
  }
}
