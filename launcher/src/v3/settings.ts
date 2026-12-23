// Causeway 3.0.0 V3 — Settings view (Install, UI Scale, Updates, Rollbacks, Folders, About)

import { ipc } from './ipc'
import { applyUiScale, refreshSnapshot, state, notify } from './state'
import { esc, openConfirmModal, toast } from './utils'

let installDraft = ''

export function renderSettings(): string {
  const s = state.snap
  const rootPath = installDraft || s?.paths.root || ''
  const rollbacks = s?.rollbacks ?? []
  const upd = state.update

  return `
    <div class="v3-page" data-testid="page-settings">
      <div class="v3-page-head">
        <div>
          <h1 class="v3-page-title">Settings</h1>
          <p class="v3-page-sub">Install location, interface scale, updates, build rollbacks and folders</p>
        </div>
      </div>

      <section>
        <div class="v3-group-label">Interface & Install</div>
        <div class="v3-list">
          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">UI scale</div>
              <div class="v3-row-desc">Adjust text and control density for ultrawide or HiDPI monitors</div>
            </div>
            <div class="v3-row-ctrl">
              <div class="v3-seg">
                ${[90, 100, 110, 120].map(pct => `
                  <button type="button" class="v3-seg-btn v3-num${state.uiScale === pct ? ' active' : ''}" data-scale="${pct}">${pct}%</button>
                `).join('')}
              </div>
            </div>
          </div>

          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">Game folder</div>
              <div class="v3-row-desc v3-mono">${esc(s?.paths.root || 'Not configured')}</div>
            </div>
            <div class="v3-row-ctrl">
              <input class="v3-input v3-mono" style="width:240px" value="${esc(rootPath)}" data-install-input aria-label="Game folder path">
              <button type="button" class="v3-btn sm primary" data-action="save-install">Apply</button>
            </div>
          </div>

          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">Quick folders</div>
              <div class="v3-row-desc">Open Causeway directories in Windows Explorer</div>
            </div>
            <div class="v3-row-ctrl">
              <button type="button" class="v3-btn sm" data-open-folder="play">Play</button>
              <button type="button" class="v3-btn sm" data-open-folder="logs">Logs</button>
              <button type="button" class="v3-btn sm" data-open-folder="saves">Saves</button>
            </div>
          </div>

          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">Desktop shortcut</div>
              <div class="v3-row-desc">Create or remove a Causeway shortcut on your Desktop</div>
            </div>
            <div class="v3-row-ctrl">
              <button type="button" class="v3-btn sm" data-action="add-shortcut">Create</button>
              <button type="button" class="v3-btn sm ghost" data-action="del-shortcut">Remove</button>
            </div>
          </div>
        </div>
      </section>

      <section>
        <div class="v3-group-label">Updates & Builds</div>
        <div class="v3-list">
          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">
                <span>Causeway v${esc(s?.version || '3.0.0')}</span>
                <span class="v3-pill v3-num">${esc(s?.build || 'Layer v74')}</span>
              </div>
              <div class="v3-row-desc">
                ${upd?.available
                  ? `Update available: v${esc(upd.version)}`
                  : upd?.error
                    ? `Update check error: ${esc(upd.error)}`
                    : 'Check GitHub releases for newer Causeway builds'}
              </div>
            </div>
            <div class="v3-row-ctrl">
              <button type="button" class="v3-btn sm" data-action="check-update">Check updates</button>
              ${upd?.available ? `<button type="button" class="v3-btn sm primary" data-action="install-update">Install update</button>` : ''}
            </div>
          </div>

          ${rollbacks.map(r => `
            <div class="v3-row">
              <div class="v3-row-text">
                <div class="v3-row-title">Rollback: ${esc(r.name)}</div>
                <div class="v3-row-desc">${esc(r.tip || r.when || r.path)}</div>
              </div>
              <div class="v3-row-ctrl">
                <button type="button" class="v3-btn sm danger" data-rollback="${esc(r.path)}" data-rollback-name="${esc(r.name)}">Restore</button>
              </div>
            </div>
          `).join('')}

          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">Reset all switches</div>
              <div class="v3-row-desc">Restore every launch.ps1 switch back to its shipped default</div>
            </div>
            <div class="v3-row-ctrl">
              <button type="button" class="v3-btn sm danger" data-action="reset-all">Reset defaults</button>
            </div>
          </div>
        </div>
      </section>

      <section class="v3-surface">
        <div class="v3-row-title">About Causeway 3.0.0</div>
        <div class="v3-row-desc" style="margin-top:6px">
          Clean-slate dark launcher and compatibility layer (GPL-3.0-or-later). Built with a single tonal design system, native frameless Win11 chrome, live DualSense haptics deck, VRAM budget planner, and Layer v74 pure-IR DXIL shader optimizations.
        </div>
      </section>
    </div>
  `
}

export function bindSettings(root: HTMLElement): void {
  root.querySelectorAll<HTMLButtonElement>('[data-scale]').forEach(btn => {
    btn.addEventListener('click', () => applyUiScale(Number(btn.dataset.scale)))
  })

  const inp = root.querySelector<HTMLInputElement>('[data-install-input]')
  inp?.addEventListener('input', () => { installDraft = inp.value })

  root.querySelector('[data-action="save-install"]')?.addEventListener('click', async () => {
    const next = (installDraft || state.snap?.paths.root || '').trim()
    if (!next) return
    try {
      state.snap = await ipc.setInstall(next)
      installDraft = ''
      toast('Game folder updated', 'ok')
      notify()
    } catch (e) { toast(String(e), 'bad') }
  })

  root.querySelectorAll<HTMLButtonElement>('[data-open-folder]').forEach(btn => {
    btn.addEventListener('click', () => {
      void ipc.openFolder(btn.dataset.openFolder!).catch(e => toast(String(e), 'bad'))
    })
  })

  root.querySelector('[data-action="add-shortcut"]')?.addEventListener('click', async () => {
    try { toast(await ipc.createShortcut() || 'Desktop shortcut created', 'ok') } catch (e) { toast(String(e), 'bad') }
  })
  root.querySelector('[data-action="del-shortcut"]')?.addEventListener('click', async () => {
    try { toast(await ipc.removeShortcut() || 'Desktop shortcut removed', 'ok') } catch (e) { toast(String(e), 'bad') }
  })

  root.querySelector('[data-action="check-update"]')?.addEventListener('click', async () => {
    try {
      state.update = await ipc.updateCheck(false)
      toast(state.update.available ? `Causeway ${state.update.version} available` : 'You are up to date', 'ok')
      notify()
    } catch (e) { toast(String(e), 'bad') }
  })

  root.querySelector('[data-action="install-update"]')?.addEventListener('click', async () => {
    try {
      await ipc.updateDownload()
      await ipc.updateInstall()
      toast('Installing update…', 'ok')
    } catch (e) { toast(String(e), 'bad') }
  })

  root.querySelectorAll<HTMLButtonElement>('[data-rollback]').forEach(btn => {
    btn.addEventListener('click', async () => {
      const ok = await openConfirmModal({
        title: `Restore ${btn.dataset.rollbackName}?`,
        bodyHtml: 'This swaps the active game binary to the selected previous build. Your saves stay safe.',
        confirmLabel: 'Restore build',
        danger: true,
      })
      if (!ok) return
      try {
        await ipc.rollback(btn.dataset.rollback!)
        await refreshSnapshot()
        toast('Build restored', 'ok')
      } catch (e) { toast(String(e), 'bad') }
    })
  })

  root.querySelector('[data-action="reset-all"]')?.addEventListener('click', async () => {
    if (!state.snap) return
    const ok = await openConfirmModal({
      title: 'Reset all switches to default?',
      bodyHtml: 'Every custom override in launch.ps1 will be reverted back to shipped defaults.',
      confirmLabel: 'Reset all',
      danger: true,
    })
    if (!ok) return
    try {
      state.snap = await ipc.resetAll(state.snap.reviewKey)
      toast('All switches reset to defaults', 'ok')
      notify()
    } catch (e) { toast(String(e), 'bad') }
  })
}
