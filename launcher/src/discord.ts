// Opt-in Discord status: "show on discord" in settings, off by default. While the game runs the
// backend (src-tauri/src/discord.rs) tells the local Discord app "playing causeway" and the mission;
// it clears when the game stops or the switch goes off. Without a Discord application id in the
// build the row says so and nothing runs.

import { invoke } from '@tauri-apps/api/core'

export const DISCORD_KEY = 'causeway.discord'

/** the stored switch: off unless it says 1 */
export function discordOn(raw: string | null): boolean {
  return raw === '1'
}

function on(): boolean {
  try {
    return discordOn(localStorage.getItem(DISCORD_KEY))
  } catch {
    return false
  }
}

let available = false
/** what was last sent: null = nothing shown, else the mission text */
let shown: string | null = null
let running: () => boolean = () => false

function row(): string {
  const checked = on()
  const desc = available
    ? 'shows "playing causeway" and the mission on your discord profile while the game runs. only the discord app on this pc is told. off by default.'
    : 'not in this build yet. it needs a discord application id.'
  return `
    <div class="setting-row">
      <div class="setting-info">
        <div class="setting-label-row"><span class="setting-label">show on discord</span></div>
        <p class="setting-desc">${desc}</p>
      </div>
      <div class="setting-control-cell">
        <label class="cw-update-toggle"><input type="checkbox" data-cw-discord="toggle"${checked ? ' checked' : ''}${available ? '' : ' disabled'}> <span>${checked && available ? 'on' : 'off'}</span></label>
      </div>
    </div>`
}

/** settings > about: the row */
export function discordRowHtml(): string {
  return `<div id="cw-discord-row">${row()}</div>`
}

function redraw(): void {
  const host = document.getElementById('cw-discord-row')
  if (host) host.innerHTML = row()
}

async function sync(): Promise<void> {
  if (!available) return
  const want = on() && running()
  if (!want) {
    if (shown !== null) {
      shown = null
      await invoke('discord_status', { mission: null, playing: false }).catch(() => {})
    }
    return
  }
  let mission = ''
  try {
    mission = (await invoke<{ mission: string } | null>('online_story'))?.mission ?? ''
  } catch {
    mission = ''
  }
  if (shown === mission) return
  const ok = await invoke<boolean>('discord_status', { mission, playing: true }).catch(() => false)
  // discord not running: try again at the next tick, without noise
  shown = ok ? mission : null
}

/** once, from main(): `isRunning` says whether the game runs */
export function initDiscord(isRunning: () => boolean): void {
  running = isRunning
  document.addEventListener('change', e => {
    const t = e.target as HTMLInputElement | null
    if (t?.dataset?.cwDiscord !== 'toggle') return
    localStorage.setItem(DISCORD_KEY, t.checked ? '1' : '0')
    redraw()
    void sync()
  })
  void invoke<boolean>('discord_available')
    .then(v => {
      available = v
      redraw()
      if (available) window.setInterval(() => void sync(), 10_000)
    })
    .catch(() => {})
}
