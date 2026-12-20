import { featureOf, showVal, stateText } from './features.ts'
import type { Snapshot, SwitchValue, ProfileView } from './types.ts'

type Change = {
  name: string
  before: SwitchValue | null
  after: SwitchValue | null
  pinned: boolean
  pinOnly: boolean
  inactive: boolean
}
export type Preview = { changes: Change[]; skipped: number; trialBlock?: string | null }
type Request = { name: string; revision: string; expected: string; expectedFrameRate: string }
export type Review = {
  request: Request
  preview?: Preview
  error?: string
  edit?: { action: 'rename' | 'duplicate'; draft: string }
}

export function profileRequest(s: Snapshot, p: ProfileView): Request {
  return { name: p.name, revision: p.revision, expected: s.reviewKey, expectedFrameRate: s.frameRate }
}

export function stillCurrent(s: Snapshot | undefined, r: Review): boolean {
  const q = r.request
  return !!s && s.reviewKey === q.expected && s.frameRate === q.expectedFrameRate &&
    s.profiles.some(p => p.name === q.name && p.revision === q.revision)
}

export function copyName(name: string, profiles: ProfileView[]): string {
  const used = new Set(profiles.map(p => p.name.toLowerCase()))
  for (let n = 1; ; n++) {
    const suffix = ' copy' + (n > 1 ? ' ' + n : '')
    // Fit the HTML field's UTF-16 limit without cutting a surrogate pair.
    const stem = name.slice(0, 32 - suffix.length).replace(/[\ud800-\udbff]$/, '').trimEnd()
    const next = stem + suffix
    if (!used.has(next.toLowerCase())) return next
  }
}

type Row = { label: string; before: string; after: string; note?: string; name?: string }
export function profileRows(s: Snapshot, p: ProfileView, data: Preview): Row[] {
  const rows: Row[] = []
  if (p.frameRate && s.frameRate !== String(p.frameRate)) {
    rows.push({ label: 'Base FPS cap', before: s.frameRate + ' FPS', after: p.frameRate + ' FPS' })
  }
  if (s.seriesS !== p.seriesS) {
    const hardware = (v: boolean) => v ? 'Series S' : 'Series X'
    rows.push({ label: 'Console', before: hardware(s.seriesS), after: hardware(p.seriesS) })
  }
  if (s.intro !== p.intro) {
    rows.push({ label: 'Intro video', before: s.intro ? 'Play' : 'Skip', after: p.intro ? 'Play' : 'Skip' })
  }
  for (const c of data.changes) {
    const sw = s.switches.find(w => w.name === c.name)
    const f = sw && featureOf(sw)
    const text = (v: SwitchValue | null) => !v ? 'Hidden' :
      sw && f ? stateText(sw, f, v) : v.on ? showVal(v.val) : 'Off'
    const label = f?.label ?? c.name.replace(/^LARP_/, '').replaceAll('_', ' ').toLowerCase()
    const notes: string[] = []
    if (c.pinOnly) notes.push(c.pinned ? 'Pin only' : 'Remove pin')
    else if (!c.pinned) notes.push('Use default')
    if (c.inactive) notes.push('Inactive on this layer')
    if (!c.before || !c.after) notes.push('Value hidden')
    rows.push({ label, before: text(c.before), after: text(c.after), note: notes.join(' · '), name: c.name })
  }
  return rows
}

export function canTry(s: Snapshot | undefined, r: Review, locked: boolean): boolean {
  return !locked && !!r.preview && !r.preview.skipped && !r.preview.trialBlock && !r.edit &&
    !r.error && stillCurrent(s, r) && !s?.profiles.find(p => p.name === r.request.name)?.active
}

export function isTrial(p: ProfileView, trial?: Request): boolean {
  return !!trial && trial.name === p.name && trial.revision === p.revision
}

export function previewHtml(s: Snapshot, p: ProfileView, r: Review, esc: (value: unknown) => string, locked = false, trial?: Request): string {
  if (r.error) return `<p class="profile-warn" role="alert">${esc(r.error)}</p>`
  if (!r.preview) return '<p role="status">Comparing with your current choices…</p>'
  const rows = profileRows(s, p, r.preview)
  const skip = r.preview.skipped
  const once = !p.active && !r.edit && !skip
  const shadows = s.iniShadows?.rows.length
  const warning = shadows ? ' F10 values still take priority.' : ''
  const reason = r.preview.trialBlock
  const playing = isTrial(p, trial)
  return `${rows.length ? `<div class="profile-scroll"${rows.length > 6 ? ' tabindex="0"' : ''}>
    <table aria-label="Changes when using ${esc(p.name)}"><thead><tr>
      <th scope="col">${rows.length} change${rows.length === 1 ? '' : 's'}</th><th scope="col">${trial ? 'Next start' : 'Current'}</th><th scope="col">${playing ? 'This run' : 'Profile'}</th>
    </tr></thead><tbody>${rows.map(v => `<tr>
      <th scope="row"${v.name ? ` title="${esc(v.name)}"` : ''}>${esc(v.label)}${v.note ? `<small>${esc(v.note)}</small>` : ''}</th>
      <td>${esc(v.before)}</td><td>${esc(v.after)}</td>
    </tr>`).join('')}</tbody></table></div>` : '<p>Your current choices match this profile.</p>'}
    ${skip ? `<p class="profile-warn">${skip} unavailable switch${skip === 1 ? '' : 'es'} will be skipped.</p>` : ''}
    ${!p.frameRate ? '<p>This profile leaves your FPS cap alone.</p>' : ''}
    ${playing ? `<div class="profile-once"><p role="status">Playing once. The next normal start uses your saved choices.${warning}</p></div>` :
      !once || trial ? '' : reason ? `<p class="profile-warn">${esc(reason)}</p>` : `<div class="profile-once">
      <p id="profile-once-note">Try this setup for one run. Your launcher choices stay saved. Game progress and in-game changes save normally.${warning}</p>
      <button type="button" class="btn sm" aria-describedby="profile-once-note" data-profile-once="${esc(p.name)}"${canTry(s, r, locked) ? '' : ' disabled'}>Play once</button>
    </div>`}`
}

export function reviewHtml(s: Snapshot, p: ProfileView, r: Review, cap: number | null, valid: boolean, esc: (v: unknown) => string, trash: string, locked = false, trial?: Request): string {
  const name = esc(p.name)
  const action = r.edit?.action === 'rename' ? 'Rename' : 'Save copy'
  const update = (p.active && (p.frameRate ?? null) === cap) || (!valid && p.frameRate)
  return `<section class="profile-review" aria-label="Details for ${name}" id="profile-review">
    <div id="profile-diff" aria-live="polite">${previewHtml(s, p, r, esc, locked, trial)}</div>
    ${r.edit ? `<div class="profile-actions">
      <input type="text" class="input" autocomplete="off" spellcheck="false" id="profile-edit" maxlength="32" aria-label="New profile name" value="${esc(r.edit.draft)}">
      <button class="btn sm primary" type="button" data-profile-confirm="${name}">${action}</button>
      <button class="btn sm ghost" type="button" data-profile-cancel="${name}">Cancel</button>
    </div>` : isTrial(p, trial) ? '' : `<div class="profile-actions">
      <button type="button" class="btn sm ghost" data-profile-rename="${name}">Rename</button>
      <button type="button" class="btn sm ghost" data-profile-duplicate="${name}">Duplicate</button>
      <button type="button" class="btn sm ghost" data-profile-save="${name}"${update ? ' disabled' : ''} title="Replace this profile with current choices${cap ? ' and ' + cap + ' FPS cap' : ' without a frame cap'}">Update from current</button>
      <button type="button" class="btn sm ghost cw-del" data-profile-delete="${name}" title="Delete this profile" aria-label="Delete ${name}">${trash}</button>
    </div>`}
  </section>`
}
