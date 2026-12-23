// Causeway 3.0.0 V3 — Play view (Hero Card, 1 quiet status line, max 1 banner, Quick Setup rows)

import lagoonUrl from '../lagoon.webp'
import { icons } from '../icons'
import { evaluateSwitchGuard } from '../switch-guard'
import { estimateVramBudget } from '../vram-budget'
import { twoCrashes } from '../wins'
import { formatDuration } from '../recap'
import { ipc } from './ipc'
import {
  applyOps,
  applyPreset,
  navigate,
  previewPreset,
  restorePreset,
  runPrecompile,
  setFrameRate,
  startGame,
  state,
  notify,
} from './state'
import { esc, fmtPlaytime, toast } from './utils'
import { presetRows } from '../hardware-presets'
import { openF10 } from '../f10-editor'

let heroMenuOpen = false

function totalPlaytimeSecs(): number {
  return state.runs.reduce((sum, r) => sum + (Number.isFinite(r.summary.seconds) ? r.summary.seconds : 0), 0)
}

function selectNotice(): { id: string; tone: 'bad' | 'warn' | 'accent'; title: string; desc: string; cta: string; action: string } | null {
  if (state.snap?.error && state.dismissedBanner !== 'snap-err') {
    return {
      id: 'snap-err',
      tone: 'bad',
      title: 'Game script not found',
      desc: state.snap.error,
      cta: 'Choose folder',
      action: 'open-settings',
    }
  }
  if (twoCrashes(state.runs) && state.dismissedBanner !== 'crash-streak') {
    return {
      id: 'crash-streak',
      tone: 'warn',
      title: 'Last two sessions crashed',
      desc: state.runs[0]?.summary.cause || 'Detected a repeated crash cause in play.log.',
      cta: 'Safe start',
      action: 'safe-start',
    }
  }
  if (state.update?.available && state.update.version && state.dismissedBanner !== 'update') {
    return {
      id: 'update',
      tone: 'accent',
      title: `Causeway ${state.update.version} is available`,
      desc: 'Review release notes and install in Settings.',
      cta: 'View update',
      action: 'open-settings',
    }
  }
  return null
}

export function renderPlay(): string {
  const s = state.snap
  const switches = s?.switches ?? []
  const guard = evaluateSwitchGuard(switches, {
    gpuName: state.hw?.gpu?.name ?? null,
    vramMb: state.hw?.gpu?.vramMb ?? null,
  })
  const vram = estimateVramBudget(switches, state.hw?.gpu?.vramMb ?? null, state.screen)
  const conflict = guard.findings.find(f => f.severity === 'conflict' || f.severity === 'warn') ?? null
  const notice = selectNotice()

  const played = fmtPlaytime(totalPlaytimeSecs())
  const lastRun = state.runs[0]
  const lastLabel = lastRun
    ? lastRun.summary.fps
      ? `Last session ${Math.round(lastRun.summary.fps)} FPS · ${formatDuration(lastRun.summary.seconds)}`
      : `Last session ${formatDuration(lastRun.summary.seconds)}`
    : 'Ready for your first launch'

  const presets = s?.hardwarePresets ?? []
  const fps = s?.frameRate || '60'
  const profiles = s?.profiles ?? []
  const preview = state.presetPreview
  const buildLabel = s?.build && s.build !== 'unknown' ? s.build : 'Layer v74'
  const shadersLabel = state.prep.running
    ? `Preparing shaders ${state.prep.total ? `${Math.round((state.prep.done / state.prep.total) * 100)}%` : '…'}`
    : 'Shaders ready'

  return `
    <div class="v3-page" data-testid="page-play">
      <section class="v3-hero" data-testid="play-hero">
        <img class="v3-hero-art" src="${lagoonUrl}" alt="" aria-hidden="true">
        <div class="v3-hero-scrim" aria-hidden="true"></div>
        <div class="v3-hero-content">
          <div>
            <div class="v3-hero-kicker">${esc(buildLabel)} · ${s?.seriesS ? 'Series S' : 'Series X'}</div>
            <h1 class="v3-hero-title">Causeway</h1>
            <div class="v3-hero-meta v3-num">
              <span>${esc(played)}</span>
              <span class="v3-muted">·</span>
              <span>${esc(lastLabel)}</span>
            </div>
          </div>
          <div class="v3-hero-actions">
            <button
              type="button"
              class="v3-play-btn"
              data-action="play"
              data-testid="play-button"
              ${state.running || !s || !!s.error ? 'disabled' : ''}
            >
              ${icons.play}
              <span>${state.running ? 'Running' : 'Play'}</span>
            </button>
            <button
              type="button"
              class="v3-more-btn"
              data-action="hero-menu"
              data-testid="play-more"
              aria-label="More launch options"
              aria-expanded="${heroMenuOpen}"
            >
              ${icons.kebab}
            </button>
            ${heroMenuOpen ? `
              <div class="v3-menu" role="menu">
                <button type="button" class="v3-menu-item" role="menuitem" data-action="safe-start">${icons.shield}<span>Safe start</span></button>
                <button type="button" class="v3-menu-item" role="menuitem" data-action="prep-play">${icons.bolt}<span>Precompile shaders</span></button>
                <button type="button" class="v3-menu-item" role="menuitem" data-action="open-f10">${icons.settings}<span>Edit in-game settings</span></button>
                <button type="button" class="v3-menu-item" role="menuitem" data-action="open-folder">${icons.folder}<span>Open game folder</span></button>
                ${state.running ? `<button type="button" class="v3-menu-item" role="menuitem" data-action="close-game">${icons.close}<span>Stop game</span></button>` : ''}
              </div>
            ` : ''}
          </div>
        </div>
      </section>

      ${conflict ? `
        <div class="v3-banner ${conflict.severity === 'conflict' ? 'bad' : 'warn'}" data-testid="guard-banner">
          <div>
            <div class="v3-banner-title">${esc(conflict.title)}</div>
            <div class="v3-banner-desc">${esc(conflict.detail)}</div>
          </div>
          <div class="v3-banner-actions">
            ${conflict.fix ? `<button type="button" class="v3-btn sm primary" data-action="guard-fix" data-testid="guard-fix-btn">${esc(conflict.fix.label)}</button>` : ''}
          </div>
        </div>
      ` : `
        <div class="v3-status-line" data-testid="play-status-line">
          <div class="v3-status-left v3-num" title="${esc(guard.synergies.map(x => x.label).join(' · ') || 'No active conflicts')}">
            <span class="v3-dot ${vram.status === 'over' ? 'bad' : vram.status === 'tight' ? 'warn' : 'ok'}"></span>
            <span>Flight check clear</span>
            <span class="v3-muted">·</span>
            <span>VRAM ${vram.usedGb.toFixed(1)}/${vram.budgetGb.toFixed(0)} GB</span>
            <span class="v3-muted">·</span>
            <span>${esc(shadersLabel)}</span>
          </div>
          <button type="button" class="v3-btn sm ghost" data-action="prep-play" ${state.prep.running ? 'disabled' : ''}>
            ${state.prep.running ? 'Preparing…' : 'Rebuild shaders'}
          </button>
        </div>
      `}

      ${notice ? `
        <div class="v3-banner ${notice.tone}" data-testid="play-notice">
          <div>
            <div class="v3-banner-title">${esc(notice.title)}</div>
            <div class="v3-banner-desc">${esc(notice.desc)}</div>
          </div>
          <div class="v3-banner-actions">
            <button type="button" class="v3-btn sm primary" data-notice-action="${notice.action}">${esc(notice.cta)}</button>
            <button type="button" class="v3-btn sm ghost" data-action="dismiss-notice" data-notice-id="${esc(notice.id)}">Dismiss</button>
          </div>
        </div>
      ` : ''}

      <section>
        <div class="v3-group-label">Quick setup</div>
        <div class="v3-list">
          ${profiles.length > 1 ? `
            <div class="v3-row">
              <div class="v3-row-text">
                <div class="v3-row-title">Profile</div>
                <div class="v3-row-desc">Switch between saved launcher setups</div>
              </div>
              <div class="v3-row-ctrl">
                <select class="v3-select" data-action="pick-profile" aria-label="Profile">
                  ${!profiles.some(p => p.active) ? `<option value="" disabled selected>Custom</option>` : ''}
                  ${profiles.map(p => `<option value="${esc(p.name)}" ${p.active ? 'selected' : ''}>${esc(p.name)}</option>`).join('')}
                </select>
              </div>
            </div>
          ` : ''}

          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">Graphics preset</div>
              <div class="v3-row-desc">Balanced and Ultra include Beer RR crisp reflections</div>
            </div>
            <div class="v3-row-ctrl">
              <div class="v3-seg" role="group" aria-label="Graphics preset">
                ${(presets.length ? presets : [
                  { id: 'low_end', label: 'Low', active: false },
                  { id: 'ps5_pro', label: 'Balanced', active: false },
                  { id: 'high_end', label: 'Ultra', active: false },
                ]).map(p => `
                  <button
                    type="button"
                    class="v3-seg-btn${p.active ? ' active accent' : ''}"
                    data-preset="${esc(p.id)}"
                    data-testid="preset-${esc(p.id)}"
                  >${esc(p.label)}</button>
                `).join('')}
              </div>
              ${s?.presetRestore ? `<button type="button" class="v3-btn sm ghost" data-action="restore-preset">Undo</button>` : ''}
            </div>
          </div>

          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">Frame cap</div>
              <div class="v3-row-desc">Base rendered FPS target before frame generation</div>
            </div>
            <div class="v3-row-ctrl">
              <div class="v3-seg" role="group" aria-label="Frame cap">
                ${[30, 40, 60].map(cap => `
                  <button
                    type="button"
                    class="v3-seg-btn v3-num${fps === String(cap) ? ' active' : ''}"
                    data-fps="${cap}"
                    data-testid="fps-${cap}"
                  >${cap}</button>
                `).join('')}
              </div>
            </div>
          </div>
        </div>
      </section>

      ${preview ? renderPresetPreviewModal(preview) : ''}
    </div>
  `
}

function renderPresetPreviewModal(p: NonNullable<typeof state.presetPreview>): string {
  const rows = state.snap ? presetRows(state.snap, p) : []
  return `
    <div class="v3-overlay" data-action="close-preview-backdrop">
      <div class="v3-modal" role="dialog" aria-modal="true" aria-label="Review ${esc(p.label)} preset">
        <div class="v3-modal-head">
          <h2>Apply ${esc(p.label)} preset</h2>
          <button type="button" class="v3-icon-btn" data-action="close-preview" aria-label="Close">×</button>
        </div>
        <div class="v3-modal-body">
          <div class="v3-muted">${esc(p.summary)}</div>
          ${p.blocked ? `<div class="v3-banner bad"><div class="v3-banner-desc">${esc(p.blocked)}</div></div>` : ''}
          ${rows.length ? `
            <table class="v3-table">
              <thead><tr><th>Setting</th><th>Before</th><th>After</th></tr></thead>
              <tbody>
                ${rows.map(r => `<tr><td>${esc(r.label)}</td><td class="v3-muted">${esc(r.before)}</td><td style="color:var(--accent)">${esc(r.after)}</td></tr>`).join('')}
              </tbody>
            </table>
          ` : `<div class="v3-empty">All preset values are already active.</div>`}
        </div>
        <div class="v3-modal-foot">
          <button type="button" class="v3-btn ghost" data-action="close-preview">Cancel</button>
          <button type="button" class="v3-btn primary" data-action="confirm-preset" data-preset-id="${esc(p.id)}" ${p.blocked ? 'disabled' : ''}>Apply ${esc(p.label)}</button>
        </div>
      </div>
    </div>
  `
}

export function bindPlay(root: HTMLElement): void {
  root.querySelector('[data-action="play"]')?.addEventListener('click', () => void startGame('normal'))
  root.querySelector('[data-action="hero-menu"]')?.addEventListener('click', e => {
    e.stopPropagation()
    heroMenuOpen = !heroMenuOpen
    notify()
  })
  if (heroMenuOpen) {
    const closeMenu = () => {
      heroMenuOpen = false
      document.removeEventListener('click', closeMenu)
      notify()
    }
    window.setTimeout(() => document.addEventListener('click', closeMenu), 0)
  }

  root.querySelectorAll('[data-action="safe-start"]').forEach(b =>
    b.addEventListener('click', () => { heroMenuOpen = false; void startGame('safe') }),
  )
  root.querySelectorAll('[data-action="prep-play"]').forEach(b =>
    b.addEventListener('click', () => { heroMenuOpen = false; void runPrecompile(false) }),
  )
  root.querySelector('[data-action="open-folder"]')?.addEventListener('click', () => {
    heroMenuOpen = false
    void ipc.openFolder('play').catch(e => toast(String(e), 'bad'))
  })
  root.querySelector('[data-action="close-game"]')?.addEventListener('click', () => {
    heroMenuOpen = false
    void ipc.closeGame().then(() => toast('Game stopped', 'ok')).catch(e => toast(String(e), 'bad'))
  })
  root.querySelector('[data-action="open-f10"]')?.addEventListener('click', () => {
    heroMenuOpen = false
    void openF10Modal()
  })

  root.querySelector('[data-action="guard-fix"]')?.addEventListener('click', () => {
    const s = state.snap
    if (!s) return
    const guard = evaluateSwitchGuard(s.switches, {
      gpuName: state.hw?.gpu?.name ?? null,
      vramMb: state.hw?.gpu?.vramMb ?? null,
    })
    const item = guard.findings.find(f => (f.severity === 'conflict' || f.severity === 'warn') && f.fix)
    if (item?.fix) void applyOps(item.fix.ops, `Applied: ${item.fix.label}`)
  })

  root.querySelector('[data-action="dismiss-notice"]')?.addEventListener('click', e => {
    const id = (e.currentTarget as HTMLElement).dataset.noticeId
    if (id) {
      state.dismissedBanner = id
      notify()
    }
  })

  root.querySelector<HTMLElement>('[data-notice-action]')?.addEventListener('click', e => {
    const act = (e.currentTarget as HTMLElement).dataset.noticeAction
    if (act === 'safe-start') void startGame('safe')
    else if (act === 'open-settings') navigate('settings')
  })

  root.querySelectorAll<HTMLButtonElement>('[data-preset]').forEach(btn => {
    btn.addEventListener('click', () => {
      const id = btn.dataset.preset!
      void previewPreset(id)
    })
  })
  root.querySelector('[data-action="restore-preset"]')?.addEventListener('click', () => void restorePreset())

  root.querySelectorAll<HTMLButtonElement>('[data-fps]').forEach(btn => {
    btn.addEventListener('click', () => void setFrameRate(Number(btn.dataset.fps)))
  })

  root.querySelector<HTMLSelectElement>('[data-action="pick-profile"]')?.addEventListener('change', async e => {
    const name = (e.currentTarget as HTMLSelectElement).value
    const s = state.snap
    const prof = s?.profiles.find(p => p.name === name)
    if (!s || !prof) return
    try {
      const next = await ipc.applyProfile(prof.name, s.reviewKey, prof.revision, s.frameRate)
      state.snap = next
      toast(`Switched to ${prof.name}`, 'ok')
      notify()
    } catch (err) {
      toast(`Profile switch failed: ${String(err)}`, 'bad')
    }
  })

  // Preset preview modal
  root.querySelectorAll('[data-action="close-preview"]').forEach(b =>
    b.addEventListener('click', () => { state.presetPreview = null; notify() }),
  )
  root.querySelector('[data-action="close-preview-backdrop"]')?.addEventListener('click', e => {
    if (e.target === e.currentTarget) { state.presetPreview = null; notify() }
  })
  root.querySelector<HTMLButtonElement>('[data-action="confirm-preset"]')?.addEventListener('click', e => {
    const id = (e.currentTarget as HTMLButtonElement).dataset.presetId
    if (id) void applyPreset(id)
  })
}

async function openF10Modal(): Promise<void> {
  const snap = state.snap
  if (!snap) return
  try {
    const rows = await ipc.f10Rows(snap.iniShadows.stamp, snap.reviewKey, snap.frameRate)
    const eff = (n: string, fb = '') => {
      const sw = snap.switches.find(x => x.name === n)
      return sw?.eff.on ? sw.eff.val.replace(/^["']|["']$/g, '') : fb
    }
    openF10({
      host: document.body,
      output: {
        cap: snap.frameRate || '60',
        multiplier: eff('LARP_FRAME_GENERATION', '0'),
        upscaler: eff('LARP_UPSCALER', 'off'),
        generator: eff('LARP_FRAME_GENERATOR', 'streamline'),
        screen: state.screen ? { width: state.screen.width, height: state.screen.height, refresh: state.screen.refresh } : null,
      },
      rows,
      fallback: name => {
        const sw = snap.switches.find(x => x.name === name)
        return sw?.eff.on ? sw.eff.val : ''
      },
      save: async changes => {
        try {
          const next = await ipc.resetIniRows(
            snap.iniShadows.stamp,
            snap.reviewKey,
            snap.frameRate,
            { edits: changes },
          )
          state.snap = next
          notify()
          toast('In-game settings saved', 'ok')
          return true
        } catch (err) {
          toast(`Save failed: ${String(err)}`, 'bad')
          return false
        }
      },
      closed: () => {},
    })
  } catch (e) {
    toast(`Could not load in-game settings: ${String(e)}`, 'bad')
  }
}
