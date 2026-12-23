// Causeway 3.0.0 V3 — Diagnostics view (Sessions & Hitch Coach | Live Console | PC Setup & Shaders)

import { diagnoseHitches } from '../hitch-coach'
import { formatDuration } from '../recap'
import { icons } from '../icons'
import { ipc } from './ipc'
import { jumpToSwitch, loadSetupData, navigate, pollLog, runPrecompile, state, notify } from './state'
import { esc, fmtBytes, openConfirmModal, toast } from './utils'

function renderSessionsSub(): string {
  const recap = state.lastRecap
  const coach = recap
    ? diagnoseHitches({
        recap,
        otherVramApps: state.gpuApps.filter(a => a.vramMb >= 400).length,
      })
    : []

  return `
    ${recap?.exists ? `
      <section>
        <div class="v3-group-label">Latest Session Summary</div>
        <div class="v3-stats" data-testid="session-stats">
          <div class="v3-stat">
            <div class="v3-stat-label">Median FPS</div>
            <div class="v3-stat-val v3-num">${recap.fpsMedian != null ? Math.round(recap.fpsMedian) : '—'}</div>
          </div>
          <div class="v3-stat">
            <div class="v3-stat-label">1% Low</div>
            <div class="v3-stat-val v3-num">${recap.fpsLow != null ? Math.round(recap.fpsLow) : '—'}</div>
          </div>
          <div class="v3-stat">
            <div class="v3-stat-label">Duration</div>
            <div class="v3-stat-val v3-num">${esc(formatDuration(recap.seconds))}</div>
          </div>
          <div class="v3-stat">
            <div class="v3-stat-label">Hitches</div>
            <div class="v3-stat-val v3-num">${recap.hitches}</div>
          </div>
        </div>
      </section>
    ` : `
      <div class="v3-surface"><div class="v3-empty">Play a session to populate FPS, VRAM and hitch diagnostics.</div></div>
    `}

    ${coach.length ? `
      <section>
        <div class="v3-group-label">Hitch Coach</div>
        <div class="v3-list" data-testid="hitch-coach-list">
          ${coach.map(c => `
            <div class="v3-row">
              <div class="v3-row-text">
                <div class="v3-row-title">
                  <span>${esc(c.title)}</span>
                  <span class="v3-pill ${c.confidence === 'Confirmed' ? 'bad' : c.confidence === 'Likely' ? 'warn' : ''}">${esc(c.confidence)}</span>
                </div>
                <div class="v3-row-desc">${esc(c.detail)}</div>
              </div>
              ${c.action ? `
                <div class="v3-row-ctrl">
                  <button
                    type="button"
                    class="v3-btn sm primary"
                    data-coach-kind="${esc(c.action.kind)}"
                    data-coach-target="${esc(c.action.target)}"
                  >${esc(c.action.label)}</button>
                </div>
              ` : ''}
            </div>
          `).join('')}
        </div>
      </section>
    ` : ''}

    <section>
      <div class="v3-between" style="margin-bottom:8px">
        <div class="v3-group-label" style="margin:0">Recent Sessions</div>
        <button type="button" class="v3-btn sm" data-action="export-logs">Export support ZIP</button>
      </div>
      <div class="v3-list">
        ${state.runs.length ? state.runs.slice(0, 12).map(r => `
          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title v3-num">
                <span>${esc(r.label || r.name)}</span>
                <span class="v3-pill ${r.summary.cause ? 'bad' : 'ok'}">${esc(r.summary.cause ? 'Crash' : 'Ended')}</span>
              </div>
              <div class="v3-row-desc v3-num">
                ${r.summary.fps ? `${Math.round(r.summary.fps)} FPS · ` : ''}${esc(formatDuration(r.summary.seconds))}${r.summary.cause ? ` · ${esc(r.summary.cause)}` : ''}
              </div>
            </div>
          </div>
        `).join('') : `<div class="v3-empty">No past runs recorded yet.</div>`}
      </div>
    </section>
  `
}

function renderConsoleSub(): string {
  const q = state.logQuery.trim().toLowerCase()
  const lines = state.logLines.filter(l => {
    if (state.logFilter !== 'all' && l.level !== state.logFilter) return false
    if (q && !`${l.target} ${l.text}`.toLowerCase().includes(q)) return false
    return true
  })

  return `
    <div class="v3-toolbar">
      <div class="v3-search">
        ${icons.search}
        <input class="v3-input" type="search" placeholder="Filter play.log…" value="${esc(state.logQuery)}" data-log-search>
      </div>
      <div class="v3-chips">
        ${(['all', 'info', 'warn', 'error'] as const).map(lvl => `
          <button type="button" class="v3-chip${state.logFilter === lvl ? ' active' : ''}" data-log-filter="${lvl}">${lvl[0].toUpperCase() + lvl.slice(1)}</button>
        `).join('')}
      </div>
      <button type="button" class="v3-btn sm" data-action="refresh-log">Refresh</button>
      <button type="button" class="v3-btn sm ghost" data-action="copy-log">Copy</button>
    </div>

    <div class="v3-log-box selectable" data-testid="live-console">
      ${lines.length
        ? lines.slice(-400).map(l => `<div class="v3-log-line ${l.level}">${l.time ? `<span class="v3-dim">${esc(l.time)}</span> ` : ''}${l.target ? `<span class="v3-muted">${esc(l.target)}:</span> ` : ''}${esc(l.text)}</div>`).join('')
        : `<div class="v3-empty">No log lines match the current filter.</div>`}
    </div>
  `
}

function renderSetupSub(): string {
  const checks = state.checks ?? []
  const cache = state.cache
  const apps = state.gpuApps
  const prep = state.prep

  return `
    <section>
      <div class="v3-between" style="margin-bottom:8px">
        <div class="v3-group-label" style="margin:0">PC Setup Checks</div>
        <button type="button" class="v3-btn sm" data-action="recheck-pc">Re-check</button>
      </div>
      <div class="v3-list" data-testid="pc-checks-list">
        ${checks.length ? checks.map(c => `
          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">
                <span class="v3-dot ${c.tone === 'ok' ? 'ok' : c.tone === 'warn' ? 'warn' : c.tone === 'bad' ? 'bad' : ''}"></span>
                <span>${esc(c.title)}</span>
              </div>
              <div class="v3-row-desc">${esc(c.detail)}</div>
            </div>
            ${c.fix ? `
              <div class="v3-row-ctrl">
                <button type="button" class="v3-btn sm primary" data-pc-fix="${esc(c.id)}">${esc(c.fix)}</button>
              </div>
            ` : ''}
          </div>
        `).join('') : `<div class="v3-empty">Running hardware and OS checks…</div>`}
      </div>
    </section>

    <section>
      <div class="v3-group-label">Shaders & Caches</div>
      <div class="v3-list">
        <div class="v3-row">
          <div class="v3-row-text">
            <div class="v3-row-title">Precompile shaders</div>
            <div class="v3-row-desc">${prep.running ? esc(prep.eta || 'Compiling shaders…') : 'Warm shader pipelines ahead of play to prevent driving hitches'}</div>
          </div>
          <div class="v3-row-ctrl">
            ${prep.running
              ? `<button type="button" class="v3-btn sm danger" data-action="prep-cancel">Cancel</button>`
              : `<button type="button" class="v3-btn sm primary" data-action="prep-run">Prepare now</button>`}
          </div>
        </div>

        <div class="v3-row">
          <div class="v3-row-text">
            <div class="v3-row-title">Shader & pipeline cache</div>
            <div class="v3-row-desc v3-num">
              Total ${fmtBytes(cache?.totalBytes)} · Old builds ${fmtBytes(cache?.oldBytes)} · Driver ${fmtBytes(cache?.driverBytes)}
            </div>
          </div>
          <div class="v3-row-ctrl">
            <button type="button" class="v3-btn sm" data-action="clear-old-cache">Trim old</button>
            <button type="button" class="v3-btn sm danger" data-action="clear-all-cache">Clear all</button>
          </div>
        </div>
      </div>
    </section>

    ${apps.length ? `
      <section>
        <div class="v3-group-label">Apps Using GPU Memory</div>
        <div class="v3-list">
          ${apps.slice(0, 8).map(a => `
            <div class="v3-row">
              <div class="v3-row-text">
                <div class="v3-row-title">${esc(a.name)}</div>
                <div class="v3-row-desc v3-num">PID ${a.pid}</div>
              </div>
              <div class="v3-row-ctrl">
                <span class="v3-pill v3-num">${Math.round(a.vramMb)} MB</span>
              </div>
            </div>
          `).join('')}
        </div>
      </section>
    ` : ''}
  `
}

export function renderDiagnostics(): string {
  const sub = state.diagnosticsSub
  let content = ''
  if (sub === 'sessions') content = renderSessionsSub()
  else if (sub === 'console') content = renderConsoleSub()
  else content = renderSetupSub()

  return `
    <div class="v3-page" data-testid="page-diagnostics">
      <div class="v3-page-head">
        <div>
          <h1 class="v3-page-title">Diagnostics</h1>
          <p class="v3-page-sub">Session performance, hitch analysis, live logs and shader caches</p>
        </div>
      </div>

      <div class="v3-subtabs" role="tablist">
        <button type="button" role="tab" class="v3-subtab${sub === 'sessions' ? ' active' : ''}" aria-selected="${sub === 'sessions'}" data-sub="sessions">Sessions & Hitch Coach</button>
        <button type="button" role="tab" class="v3-subtab${sub === 'console' ? ' active' : ''}" aria-selected="${sub === 'console'}" data-sub="console">Live Console</button>
        <button type="button" role="tab" class="v3-subtab${sub === 'setup' ? ' active' : ''}" aria-selected="${sub === 'setup'}" data-sub="setup">PC Setup & Shaders</button>
      </div>

      ${content}
    </div>
  `
}

export function bindDiagnostics(root: HTMLElement): void {
  root.querySelectorAll<HTMLButtonElement>('[data-sub]').forEach(btn => {
    btn.addEventListener('click', () => navigate('diagnostics', btn.dataset.sub))
  })

  root.querySelectorAll<HTMLButtonElement>('[data-coach-kind]').forEach(btn => {
    btn.addEventListener('click', () => {
      const kind = btn.dataset.coachKind
      const target = btn.dataset.coachTarget || ''
      if (kind === 'prepare-shaders') void runPrecompile(false)
      else if (kind === 'check-gpu-apps') navigate('diagnostics', 'setup')
      else if (kind === 'open-controls') navigate('controller')
      else if (kind === 'switch-search') jumpToSwitch(target)
    })
  })

  root.querySelector('[data-action="export-logs"]')?.addEventListener('click', async () => {
    try {
      const out = await ipc.exportLogs(state.hw?.gpu?.name || '', [])
      toast(`Support bundle saved: ${out}`, 'ok')
    } catch (e) { toast(String(e), 'bad') }
  })

  const logInput = root.querySelector<HTMLInputElement>('[data-log-search]')
  logInput?.addEventListener('input', () => {
    state.logQuery = logInput.value
    const box = root.querySelector<HTMLElement>('[data-testid="live-console"]')
    if (box) {
      const q = state.logQuery.trim().toLowerCase()
      const lines = state.logLines.filter(l => {
        if (state.logFilter !== 'all' && l.level !== state.logFilter) return false
        if (q && !`${l.target} ${l.text}`.toLowerCase().includes(q)) return false
        return true
      })
      box.innerHTML = lines.length
        ? lines.slice(-400).map(l => `<div class="v3-log-line ${l.level}">${l.time ? `<span class="v3-dim">${esc(l.time)}</span> ` : ''}${l.target ? `<span class="v3-muted">${esc(l.target)}:</span> ` : ''}${esc(l.text)}</div>`).join('')
        : `<div class="v3-empty">No log lines match the current filter.</div>`
    }
  })

  root.querySelectorAll<HTMLButtonElement>('[data-log-filter]').forEach(btn => {
    btn.addEventListener('click', () => {
      state.logFilter = btn.dataset.logFilter as typeof state.logFilter
      notify()
    })
  })

  root.querySelector('[data-action="refresh-log"]')?.addEventListener('click', () => void pollLog(false))
  root.querySelector('[data-action="copy-log"]')?.addEventListener('click', async () => {
    const text = state.logLines.map(l => `${l.time} ${l.level.toUpperCase()} ${l.target ? `${l.target}: ` : ''}${l.text}`.trim()).join('\n')
    try {
      await navigator.clipboard.writeText(text)
      toast('Log copied to clipboard', 'ok')
    } catch { toast('Copy failed', 'bad') }
  })

  root.querySelector('[data-action="recheck-pc"]')?.addEventListener('click', () => void loadSetupData())
  root.querySelectorAll<HTMLButtonElement>('[data-pc-fix]').forEach(btn => {
    btn.addEventListener('click', async () => {
      try {
        const res = await ipc.pcFix(btn.dataset.pcFix!)
        toast(res || 'Fix applied', 'ok')
        await loadSetupData()
      } catch (e) { toast(String(e), 'bad') }
    })
  })

  root.querySelector('[data-action="prep-run"]')?.addEventListener('click', () => void runPrecompile(false))
  root.querySelector('[data-action="prep-cancel"]')?.addEventListener('click', async () => {
    try {
      await ipc.precompileCancel()
      state.prep.running = false
      notify()
    } catch (e) { toast(String(e), 'bad') }
  })

  root.querySelector('[data-action="clear-old-cache"]')?.addEventListener('click', async () => {
    try {
      const freed = await ipc.cacheClearOld()
      toast(`Trimmed ${fmtBytes(freed)} of old caches`, 'ok')
      await loadSetupData()
    } catch (e) { toast(String(e), 'bad') }
  })

  root.querySelector('[data-action="clear-all-cache"]')?.addEventListener('click', async () => {
    const ok = await openConfirmModal({
      title: 'Clear all shader & pipeline caches?',
      bodyHtml: 'The next launch will rebuild compiled shaders. Saves and settings are unaffected.',
      confirmLabel: 'Clear caches',
      danger: true,
    })
    if (!ok) return
    try {
      const freed = await ipc.clearCache()
      toast(`Cleared ${fmtBytes(freed)}`, 'ok')
      await loadSetupData()
    } catch (e) { toast(String(e), 'bad') }
  })
}
