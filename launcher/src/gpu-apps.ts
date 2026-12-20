// A snapshot exists only inside its PC Setup card. Removing the card
// dismisses the result. Never add process labels to state or support data.
import { invoke } from '@tauri-apps/api/core'
import './gpu-apps.css'

type Estimate = { name: string; mib: number }

export function gpuAppsHtml(): string {
  return `<section class="gpu-apps" aria-label="Other apps using GPU memory">
    <div class="gpu-apps-head">
      <div><h3>GPU memory in other apps</h3>
      <p>Check this Windows session once. Nothing closes.</p></div>
      <div class="gpu-apps-tools">
        <button type="button" class="btn sm ghost" data-action="gpu-hide" hidden>Hide</button>
        <button type="button" class="btn sm" data-action="gpu-check" aria-controls="gpu-results" aria-expanded="false">Check apps</button>
      </div>
    </div>
    <div id="gpu-results" role="status" aria-live="polite" aria-atomic="true" hidden></div>
  </section>`
}

function text(tag: 'p' | 'strong' | 'span', value: string) {
  const e = document.createElement(tag)
  e.textContent = value
  return e
}

function render(target: HTMLElement, samples: Estimate[]) {
  const stamp = new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })
  target.replaceChildren()
  if (!samples.length) {
    target.append(text('p', `${stamp} · No other readable processes at 128 MiB or above.`))
    return
  }
  target.append(text('p', `${stamp} · Largest other processes at 128 MiB or above`))
  const list = document.createElement('ol')
  for (const app of samples) {
    const li = document.createElement('li')
    const rail = text('span', '')
    rail.setAttribute('aria-hidden', 'true')
    rail.style.setProperty('--length', `${Math.min(100, 100 * app.mib / samples[0].mib).toFixed(2)}%`)
    li.append(text('span', app.name), rail, text('strong', `${app.mib.toLocaleString()} MiB`))
    list.append(li)
  }
  target.append(list, text('p', 'Windows estimates can overlap. Each row shows the largest reading for one process across your GPUs. Only visible here.'))
}

export async function gpuCheck(hide = false): Promise<void> {
  const host = document.querySelector<HTMLElement>('.gpu-apps')
  const target = host?.querySelector<HTMLElement>('#gpu-results')
  const check = host?.querySelector<HTMLButtonElement>('[data-action="gpu-check"]')
  const clear = host?.querySelector<HTMLButtonElement>('[data-action="gpu-hide"]')
  if (!target || !check || !clear || check.getAttribute('aria-busy') === 'true') return
  check.focus({ preventScroll: true })
  check.setAttribute('aria-expanded', String(!hide))
  target.hidden = hide
  clear.hidden = true
  target.replaceChildren()
  if (hide) {
    check.textContent = 'Check apps'
    return
  }
  check.setAttribute('aria-busy', 'true')
  check.setAttribute('aria-disabled', 'true')
  check.textContent = 'Checking…'
  try {
    const rows = await invoke<Estimate[]>('gpu_apps')
    if (!target.isConnected) return
    if (!Array.isArray(rows) || rows.length > 4 || rows.some(row => typeof row.name !== 'string' ||
        /[\/\\:]/.test(row.name) || !Number.isSafeInteger(row.mib) || row.mib < 128)) throw new Error()
    render(target, rows)
  } catch {
    if (target.isConnected) target.append(text('p', 'No GPU estimate available. Try again or check Dedicated GPU memory in Task Manager.'))
  } finally {
    check.removeAttribute('aria-busy')
    check.removeAttribute('aria-disabled')
    check.textContent = 'Check again'
    clear.hidden = false
  }
}
