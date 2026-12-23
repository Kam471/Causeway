// Causeway 3.0.0 V3 — Mods & Saves view (Add-ons & VISE | Multiplayer | Profiles & Saves)

import { ipc } from './ipc'
import { applyOps, loadModsData, navigate, refreshSnapshot, state, notify } from './state'
import { esc, fmtBytes, openConfirmModal, toast } from './utils'

let newProfileName = ''

function renderAddonsSub(): string {
  const addons = state.addons
  const vise = state.vise
  const mfg = state.snap?.mfgUnlocker

  return `
    <section>
      <div class="v3-group-label">Bundled Add-ons</div>
      <div class="v3-list" data-testid="addons-list">
        ${addons.length ? addons.map(a => `
          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">
                <span>${esc(a.name)}</span>
                ${a.version ? `<span class="v3-pill v3-num">${esc(a.version)}</span>` : ''}
                ${a.installed ? `<span class="v3-pill ok">Installed</span>` : ''}
              </div>
              <div class="v3-row-desc">${esc(a.description || 'Optional Causeway add-on')}</div>
            </div>
            <div class="v3-row-ctrl">
              ${a.installed
                ? `<button type="button" class="v3-btn sm danger" data-addon-remove="${esc(a.id)}">Remove</button>`
                : `<button type="button" class="v3-btn sm primary" data-addon-install="${esc(a.id)}">Install</button>`}
            </div>
          </div>
        `).join('') : `<div class="v3-empty">No add-ons reported by backend.</div>`}

        <div class="v3-row">
          <div class="v3-row-text">
            <div class="v3-row-title">
              <span>External MFG Unlocker DLLs</span>
              ${mfg?.installed?.length ? `<span class="v3-pill ok">${mfg.installed.length} installed</span>` : ''}
            </div>
            <div class="v3-row-desc">Optional external multi-frame generation package in play\\bin\\mfg</div>
          </div>
          <div class="v3-row-ctrl">
            ${mfg?.installed?.length
              ? `<button type="button" class="v3-btn sm danger" data-action="mfg-remove">Remove</button>`
              : `<button type="button" class="v3-btn sm" data-action="mfg-download">Download</button>`}
          </div>
        </div>
      </div>
    </section>

    <section>
      <div class="v3-group-label">VISE Scripts & Plugins</div>
      <div class="v3-list" data-testid="vise-list">
        ${vise?.items?.length ? vise.items.map(it => `
          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">
                <span>${esc(it.name)}</span>
                <span class="v3-pill">${esc(it.kind)}</span>
                ${it.conflict ? `<span class="v3-pill warn">Conflict</span>` : ''}
              </div>
            </div>
            <div class="v3-row-ctrl">
              <button
                type="button"
                role="switch"
                class="v3-toggle"
                aria-checked="${it.enabled}"
                data-vise-kind="${esc(it.kind)}"
                data-vise-name="${esc(it.name)}"
              >
                <span class="v3-toggle-state">${it.enabled ? 'On' : 'Off'}</span>
                <span class="v3-toggle-track"><span class="v3-toggle-thumb"></span></span>
              </button>
            </div>
          </div>
        `).join('') : `<div class="v3-empty">No VISE plugins or scripts found. Open the mods folder to add files.</div>`}
      </div>
    </section>
  `
}

function renderMultiplayerSub(): string {
  const coopSw = state.snap?.switches.find(s => s.name === 'LARP_COOP_SESSION')
  const coopOn = !coopSw || !coopSw.eff.on || coopSw.eff.val !== '"0"'

  return `
    <section>
      <div class="v3-group-label">Co-op Session</div>
      <div class="v3-list">
        <div class="v3-row">
          <div class="v3-row-text">
            <div class="v3-row-title">Enable peer co-op session</div>
            <div class="v3-row-desc">Allow direct co-op invite links and session sync when launching</div>
          </div>
          <div class="v3-row-ctrl">
            <button
              type="button"
              role="switch"
              class="v3-toggle"
              aria-checked="${coopOn}"
              data-action="toggle-coop"
              ${coopSw ? '' : 'disabled'}
            >
              <span class="v3-toggle-state">${coopOn ? 'On' : 'Off'}</span>
              <span class="v3-toggle-track"><span class="v3-toggle-thumb"></span></span>
            </button>
          </div>
        </div>

        <div class="v3-row">
          <div class="v3-row-text">
            <div class="v3-row-title">Copy co-op invite</div>
            <div class="v3-row-desc">Generate a session invite link to share with friends</div>
          </div>
          <div class="v3-row-ctrl">
            <button type="button" class="v3-btn sm primary" data-action="copy-invite">Copy invite</button>
          </div>
        </div>
      </div>
    </section>

    <section class="v3-surface">
      <div class="v3-row-title">Community Multiplayer Frameworks</div>
      <div class="v3-row-desc" style="margin-top:6px">
        Dedicated roleplay frameworks like AmericasM (external AGPL-3.0 project) run independently alongside the compatibility layer. Causeway keeps your saves and profiles isolated so external multiplayer setups never overwrite single-player slots.
      </div>
    </section>
  `
}

function renderProfilesSub(): string {
  const profiles = state.snap?.profiles ?? []
  const saves = state.saves

  return `
    <section>
      <div class="v3-group-label">Saved Profiles</div>
      <div class="v3-toolbar" style="margin-bottom:10px">
        <input class="v3-input" type="text" placeholder="New profile name…" value="${esc(newProfileName)}" data-profile-input style="max-width:260px">
        <button type="button" class="v3-btn sm primary" data-action="save-profile">Save current setup</button>
      </div>
      <div class="v3-list" data-testid="profiles-list">
        ${profiles.length ? profiles.map(p => `
          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">
                <span>${esc(p.name)}</span>
                ${p.active ? `<span class="v3-pill ok">Active</span>` : ''}
                ${p.frameRate ? `<span class="v3-pill v3-num">${esc(p.frameRate)} FPS</span>` : ''}
              </div>
              <div class="v3-row-desc">${p.count} custom switch${p.count === 1 ? '' : 'es'}</div>
            </div>
            <div class="v3-row-ctrl">
              ${!p.active ? `<button type="button" class="v3-btn sm primary" data-profile-apply="${esc(p.name)}">Activate</button>` : ''}
              ${profiles.length > 1 ? `<button type="button" class="v3-btn sm danger" data-profile-delete="${esc(p.name)}">Delete</button>` : ''}
            </div>
          </div>
        `).join('') : `<div class="v3-empty">No saved profiles yet.</div>`}
      </div>
    </section>

    <section>
      <div class="v3-between" style="margin-bottom:8px">
        <div class="v3-group-label" style="margin:0">Save Backups</div>
        <div class="v3-flex">
          <button type="button" class="v3-btn sm ghost" data-action="open-saves-folder">Open folder</button>
          <button type="button" class="v3-btn sm primary" data-action="backup-saves">Back up now</button>
        </div>
      </div>
      <div class="v3-list" data-testid="saves-list">
        ${saves?.backups?.length ? saves.backups.map(b => `
          <div class="v3-row">
            <div class="v3-row-text">
              <div class="v3-row-title">${esc(b.name)}</div>
              <div class="v3-row-desc v3-num">${esc(b.when || '')}${b.bytes ? ` · ${fmtBytes(b.bytes)}` : ''}</div>
            </div>
            <div class="v3-row-ctrl">
              <button type="button" class="v3-btn sm" data-save-restore="${esc(b.name)}">Restore</button>
              <button type="button" class="v3-btn sm danger" data-save-delete="${esc(b.name)}">Delete</button>
            </div>
          </div>
        `).join('') : `<div class="v3-empty">No save backups created yet.</div>`}
      </div>
    </section>
  `
}

export function renderMods(): string {
  const sub = state.modsSub
  let content = ''
  if (sub === 'addons') content = renderAddonsSub()
  else if (sub === 'multiplayer') content = renderMultiplayerSub()
  else content = renderProfilesSub()

  return `
    <div class="v3-page" data-testid="page-mods">
      <div class="v3-page-head">
        <div>
          <h1 class="v3-page-title">Mods & Saves</h1>
          <p class="v3-page-sub">Add-ons, VISE scripts, co-op sessions, launcher profiles and save backups</p>
        </div>
      </div>

      <div class="v3-subtabs" role="tablist">
        <button type="button" role="tab" class="v3-subtab${sub === 'addons' ? ' active' : ''}" aria-selected="${sub === 'addons'}" data-sub="addons">Add-ons & VISE</button>
        <button type="button" role="tab" class="v3-subtab${sub === 'multiplayer' ? ' active' : ''}" aria-selected="${sub === 'multiplayer'}" data-sub="multiplayer">Multiplayer</button>
        <button type="button" role="tab" class="v3-subtab${sub === 'profiles' ? ' active' : ''}" aria-selected="${sub === 'profiles'}" data-sub="profiles">Profiles & Saves</button>
      </div>

      ${content}
    </div>
  `
}

export function bindMods(root: HTMLElement): void {
  root.querySelectorAll<HTMLButtonElement>('[data-sub]').forEach(btn => {
    btn.addEventListener('click', () => navigate('mods', btn.dataset.sub))
  })

  root.querySelectorAll<HTMLButtonElement>('[data-addon-install]').forEach(btn => {
    btn.addEventListener('click', async () => {
      try {
        const msg = await ipc.addonInstall(btn.dataset.addonInstall!)
        toast(msg || 'Add-on installed', 'ok')
        await loadModsData()
      } catch (e) { toast(String(e), 'bad') }
    })
  })

  root.querySelectorAll<HTMLButtonElement>('[data-addon-remove]').forEach(btn => {
    btn.addEventListener('click', async () => {
      try {
        const msg = await ipc.addonRemove(btn.dataset.addonRemove!)
        toast(msg || 'Add-on removed', 'ok')
        await loadModsData()
      } catch (e) { toast(String(e), 'bad') }
    })
  })

  root.querySelector('[data-action="mfg-download"]')?.addEventListener('click', async () => {
    try {
      const res = await ipc.mfgDownload()
      state.snap = res.snapshot
      toast(res.message || 'MFG files installed', 'ok')
      notify()
    } catch (e) { toast(String(e), 'bad') }
  })

  root.querySelector('[data-action="mfg-remove"]')?.addEventListener('click', async () => {
    try {
      const res = await ipc.mfgRemove()
      state.snap = res.snapshot
      toast(res.message || 'MFG files removed', 'ok')
      notify()
    } catch (e) { toast(String(e), 'bad') }
  })

  root.querySelectorAll<HTMLButtonElement>('[data-vise-name]').forEach(btn => {
    btn.addEventListener('click', async () => {
      const next = btn.getAttribute('aria-checked') !== 'true'
      try {
        state.vise = await ipc.viseToggle(btn.dataset.viseKind!, btn.dataset.viseName!, next)
        notify()
      } catch (e) { toast(String(e), 'bad') }
    })
  })

  root.querySelector('[data-action="toggle-coop"]')?.addEventListener('click', e => {
    const next = (e.currentTarget as HTMLElement).getAttribute('aria-checked') !== 'true'
    void applyOps([next ? { name: 'LARP_COOP_SESSION', on: false } : { name: 'LARP_COOP_SESSION', on: true, val: '"0"' }])
  })

  root.querySelector('[data-action="copy-invite"]')?.addEventListener('click', async () => {
    try {
      const link = await ipc.coopInvite()
      await navigator.clipboard.writeText(link)
      toast('Co-op invite copied to clipboard', 'ok')
    } catch (e) { toast(String(e), 'bad') }
  })

  const profInput = root.querySelector<HTMLInputElement>('[data-profile-input]')
  profInput?.addEventListener('input', () => { newProfileName = profInput.value })

  root.querySelector('[data-action="save-profile"]')?.addEventListener('click', async () => {
    const name = newProfileName.trim()
    if (!name || !state.snap) return toast('Enter a profile name first', 'warn')
    try {
      state.snap = await ipc.saveProfile(name, state.snap.reviewKey, undefined, state.snap.frameRate)
      newProfileName = ''
      toast(`Saved profile "${name}"`, 'ok')
      notify()
    } catch (e) { toast(String(e), 'bad') }
  })

  root.querySelectorAll<HTMLButtonElement>('[data-profile-apply]').forEach(btn => {
    btn.addEventListener('click', async () => {
      const s = state.snap
      const prof = s?.profiles.find(p => p.name === btn.dataset.profileApply)
      if (!s || !prof) return
      try {
        state.snap = await ipc.applyProfile(prof.name, s.reviewKey, prof.revision, s.frameRate)
        toast(`Activated ${prof.name}`, 'ok')
        notify()
      } catch (e) { toast(String(e), 'bad') }
    })
  })

  root.querySelectorAll<HTMLButtonElement>('[data-profile-delete]').forEach(btn => {
    btn.addEventListener('click', async () => {
      const s = state.snap
      const prof = s?.profiles.find(p => p.name === btn.dataset.profileDelete)
      if (!s || !prof) return
      const ok = await openConfirmModal({
        title: `Delete profile "${prof.name}"?`,
        bodyHtml: 'Your active game settings stay untouched, only the saved profile slot is removed.',
        confirmLabel: 'Delete',
        danger: true,
      })
      if (!ok) return
      try {
        state.snap = await ipc.manageProfile(prof.name, s.reviewKey, prof.revision, { kind: 'delete' })
        toast(`Deleted ${prof.name}`, 'ok')
        notify()
      } catch (e) { toast(String(e), 'bad') }
    })
  })

  root.querySelector('[data-action="open-saves-folder"]')?.addEventListener('click', () => {
    void ipc.openFolder('saves').catch(e => toast(String(e), 'bad'))
  })

  root.querySelector('[data-action="backup-saves"]')?.addEventListener('click', async () => {
    try {
      const msg = await ipc.backupSaves()
      toast(msg || 'Save backup created', 'ok')
      await loadModsData()
    } catch (e) { toast(String(e), 'bad') }
  })

  root.querySelectorAll<HTMLButtonElement>('[data-save-restore]').forEach(btn => {
    btn.addEventListener('click', async () => {
      const name = btn.dataset.saveRestore!
      const ok = await openConfirmModal({
        title: `Restore "${name}"?`,
        bodyHtml: 'Your current save folder will be backed up automatically before restoring.',
        confirmLabel: 'Restore',
      })
      if (!ok) return
      try {
        const msg = await ipc.restoreSaves(name)
        toast(msg || 'Save restored', 'ok')
        await refreshSnapshot()
      } catch (e) { toast(String(e), 'bad') }
    })
  })

  root.querySelectorAll<HTMLButtonElement>('[data-save-delete]').forEach(btn => {
    btn.addEventListener('click', async () => {
      const name = btn.dataset.saveDelete!
      try {
        await ipc.deleteBackup(name)
        toast(`Deleted backup ${name}`, 'ok')
        await loadModsData()
      } catch (e) { toast(String(e), 'bad') }
    })
  })
}
