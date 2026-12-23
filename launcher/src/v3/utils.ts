// Causeway 3.0.0 V3 — small formatting, escaping and toast helpers

import type { LogLine } from '../types'

export function esc(value: unknown): string {
  return String(value ?? '').replace(/[&<>"']/g, c => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  })[c]!)
}

export function unq(value: string): string {
  return value.trim().replace(/^["']|["']$/g, '')
}

export function fmtBytes(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes < 0) return '—'
  if (bytes < 1024) return `${Math.round(bytes)} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(0)} MB`
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`
}

export function fmtPlaytime(totalSecs: number): string {
  if (!Number.isFinite(totalSecs) || totalSecs <= 0) return '0 min played'
  const mins = Math.round(totalSecs / 60)
  if (mins < 60) return `${mins} min played`
  const h = Math.floor(mins / 60)
  const m = mins % 60
  return m ? `${h} h ${m} m played` : `${h} h played`
}

export function parseLogLine(raw: string): LogLine {
  const clean = raw.replace(/\x1b\[[0-9;]*m/g, '').trimEnd()
  const m = /^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(?:\.\d+)?Z?\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s+(?:(\S+?):\s)?(.*)$/.exec(clean)
  if (!m) {
    return { time: '', level: 'out', target: '', text: clean }
  }
  const lvl = m[2].toLowerCase()
  const level: LogLine['level'] =
    lvl === 'warn' ? 'warn' : lvl === 'error' ? 'error' : lvl === 'info' ? 'info' : 'debug'
  return { time: m[1].slice(11), level, target: m[3] ?? '', text: m[4] }
}

export function toast(message: string, tone: 'ok' | 'warn' | 'bad' | 'info' = 'info'): void {
  let host = document.getElementById('v3-toasts')
  if (!host) {
    host = document.createElement('div')
    host.id = 'v3-toasts'
    host.className = 'v3-toasts'
    document.body.appendChild(host)
  }
  const el = document.createElement('div')
  el.className = `v3-toast ${tone === 'info' ? '' : tone}`
  el.textContent = message
  host.appendChild(el)
  window.setTimeout(() => {
    el.style.opacity = '0'
    el.style.transition = 'opacity 220ms ease'
    window.setTimeout(() => el.remove(), 240)
  }, 3200)
}

export function shortGpuName(raw: string | null | undefined): string {
  if (!raw) return ''
  return raw
    .replace(/^NVIDIA\s+GeForce\s+/i, '')
    .replace(/^AMD\s+Radeon\s+/i, '')
    .replace(/^Intel\s+/i, '')
    .trim()
}

export function openConfirmModal(opts: {
  title: string
  bodyHtml: string
  confirmLabel?: string
  danger?: boolean
  cancelLabel?: string
}): Promise<boolean> {
  return new Promise(resolve => {
    const overlay = document.createElement('div')
    overlay.className = 'v3-overlay'
    overlay.innerHTML = `
      <div class="v3-modal" role="dialog" aria-modal="true" aria-label="${esc(opts.title)}">
        <div class="v3-modal-head">
          <h2>${esc(opts.title)}</h2>
          <button type="button" class="v3-icon-btn" data-act="cancel" aria-label="Close">×</button>
        </div>
        <div class="v3-modal-body">${opts.bodyHtml}</div>
        <div class="v3-modal-foot">
          <button type="button" class="v3-btn ghost" data-act="cancel">${esc(opts.cancelLabel ?? 'Cancel')}</button>
          <button type="button" class="v3-btn ${opts.danger ? 'danger' : 'primary'}" data-act="ok">${esc(opts.confirmLabel ?? 'Confirm')}</button>
        </div>
      </div>`
    const done = (result: boolean) => {
      document.removeEventListener('keydown', onKey)
      overlay.remove()
      resolve(result)
    }
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') done(false)
    }
    document.addEventListener('keydown', onKey)
    overlay.addEventListener('click', e => {
      if (e.target === overlay) return done(false)
      const btn = (e.target as HTMLElement).closest<HTMLElement>('[data-act]')
      if (!btn) return
      done(btn.dataset.act === 'ok')
    })
    document.body.appendChild(overlay)
  })
}

export function openTextModal(title: string, content: string, copyLabel = 'Copy'): void {
  const overlay = document.createElement('div')
  overlay.className = 'v3-overlay'
  overlay.innerHTML = `
    <div class="v3-modal" role="dialog" aria-modal="true" aria-label="${esc(title)}">
      <div class="v3-modal-head">
        <h2>${esc(title)}</h2>
        <button type="button" class="v3-icon-btn" data-act="close" aria-label="Close">×</button>
      </div>
      <div class="v3-modal-body">
        <textarea class="v3-textarea selectable" rows="16" readonly>${esc(content)}</textarea>
      </div>
      <div class="v3-modal-foot">
        <button type="button" class="v3-btn ghost" data-act="close">Close</button>
        <button type="button" class="v3-btn primary" data-act="copy">${esc(copyLabel)}</button>
      </div>
    </div>`
  const done = () => {
    document.removeEventListener('keydown', onKey)
    overlay.remove()
  }
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') done()
  }
  document.addEventListener('keydown', onKey)
  overlay.addEventListener('click', async e => {
    if (e.target === overlay) return done()
    const btn = (e.target as HTMLElement).closest<HTMLElement>('[data-act]')
    if (!btn) return
    if (btn.dataset.act === 'copy') {
      try {
        await navigator.clipboard.writeText(content)
        toast('Copied to clipboard', 'ok')
      } catch {
        toast('Clipboard copy failed', 'bad')
      }
      return
    }
    done()
  })
  document.body.appendChild(overlay)
}
