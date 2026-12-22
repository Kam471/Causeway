// Hardware presets: pure view helpers for the Play page row and its review
// panel. The backend owns every preset value and validates it against the
// launch script and game settings catalog; nothing here invents a control.
import { featureOf, showVal, stateText } from './features.ts'
import type { HardwarePresetPreview, HardwarePresetView, Snapshot, SwitchValue } from './types.ts'

export interface PresetRow {
  label: string
  before: string
  after: string
  note?: string
  name?: string
}

function valueText(s: Snapshot, name: string, v: SwitchValue | null): string {
  if (!v) return 'Hidden'
  const sw = s.switches.find(w => w.name === name)
  const f = sw && featureOf(sw)
  return sw && f ? stateText(sw, f, v) : v.on ? showVal(v.val) : 'Off'
}

/** Rows for the review table, matching the profile review's wording. */
export function presetRows(s: Snapshot, p: HardwarePresetPreview): PresetRow[] {
  const rows: PresetRow[] = []
  if (p.capAfter && p.capAfter !== p.capBefore) {
    rows.push({ label: 'Base FPS cap', before: p.capBefore + ' FPS', after: p.capAfter + ' FPS' })
  }
  if (p.seriesSBefore !== p.seriesSAfter) {
    const hardware = (v: boolean) => v ? 'Series S' : 'Series X'
    rows.push({ label: 'Console', before: hardware(p.seriesSBefore), after: hardware(p.seriesSAfter) })
  }
  for (const c of p.switches) {
    const sw = s.switches.find(w => w.name === c.name)
    const f = sw && featureOf(sw)
    const label = f?.label ?? c.name.replace(/^LARP_/, '').replaceAll('_', ' ').toLowerCase()
    rows.push({
      label,
      before: valueText(s, c.name, c.before),
      after: valueText(s, c.name, c.after),
      note: c.before && c.after ? undefined : 'Value hidden',
      name: c.name,
    })
  }
  for (const c of p.settings) {
    rows.push({
      label: c.label,
      before: c.before ?? 'Default',
      after: c.after ?? 'Default',
      note: 'In-game setting',
      name: c.key,
    })
  }
  return rows
}

export function presetHint(s: Snapshot): string {
  const active = (s.hardwarePresets ?? []).find(p => p.active)
  const beer = s.beerRrActive ? ' · Beer RR on' : ''
  return active
    ? `${active.label} active · ${active.tag}${beer}`
    : `Choose a GPU tier. Resolution, HDR, ultrawide layout and frame generator stay as you set them.${beer}`
}

export function beerRrToggleHtml(
  active: boolean,
  esc: (v: unknown) => string,
  locked: boolean,
  rtxKnownNonRtx = false,
  busy = false,
): string {
  const off = locked || busy || rtxKnownNonRtx
  const tip = rtxKnownNonRtx
    ? 'Requires NVIDIA RTX (runs on DLSS Ray Reconstruction)'
    : active
      ? 'Beer RR is ON: DLSS Ray Reconstruction, raw Beer reflections, crisp RT Ultra, alias share off, full reflections off. Click to turn off.'
      : 'Turn on Beer RR crisp raw reflections alongside your current tier and frame generation (requires NVIDIA RTX).'
  return `<button type="button" class="filter-pill cw-beer-rr" data-action="beer-rr-toggle" aria-pressed="${active}"${off ? ' disabled' : ''} title="${esc(tip)}"><span>Beer RR</span></button>`
}

export function presetButtonsHtml(
  presets: HardwarePresetView[],
  esc: (v: unknown) => string,
  locked: boolean,
  busyId = '',
): string {
  if (!presets.length) return ''
  return `<div class="segmented cw-pills" role="group" aria-label="Hardware presets">${presets
    .map(p => {
      const busy = busyId === p.id
      const off = locked || p.active || !!busyId
      const tip = busy ? `Applying ${p.label}...` : `${p.summary}\n${p.tag}`
      return `<button type="button" class="seg-btn" data-hw-preset="${esc(p.id)}" aria-pressed="${p.active}"${off ? ' disabled' : ''} title="${esc(tip)}">${esc(p.label)}${busy ? '...' : ''}</button>`
    })
    .join('')}</div>`
}

export function presetReviewButtonHtml(open: boolean, locked: boolean): string {
  return `<button type="button" class="btn sm ghost" data-action="hw-review" aria-expanded="${open}" aria-controls="hw-preview"${locked ? ' disabled' : ''}>${open ? 'Close review' : 'Review'}</button>`
}

export function presetRestoreButtonHtml(label: string, esc: (v: unknown) => string, locked: boolean): string {
  return `<button type="button" class="btn sm ghost" data-action="hw-restore" title="Put back the launcher choices and settings.ini from before ${esc(label)}"${locked ? ' disabled' : ''}>Restore previous</button>`
}

export function previewPickerHtml(
  presets: HardwarePresetView[],
  currentId: string,
  esc: (v: unknown) => string,
  locked: boolean,
): string {
  return `<div class="segmented cw-pills" role="group" aria-label="Review a hardware preset">${presets
    .map(p => `<button type="button" class="seg-btn" data-hw-pick="${esc(p.id)}" aria-pressed="${p.id === currentId}"${locked ? ' disabled' : ''}>${esc(p.label)}</button>`)
    .join('')}</div>`
}

export function presetPreviewHtml(
  s: Snapshot,
  p: HardwarePresetPreview,
  esc: (v: unknown) => string,
  locked: boolean,
  busy = false,
): string {
  const rows = presetRows(s, p)
  const disabled = locked || busy || !!p.blocked || rows.length === 0
  const label = esc(p.label)
  const warnings: string[] = []
  if (p.blocked) warnings.push(p.blocked)
  if (p.skipped) warnings.push(`${p.skipped} unavailable switch${p.skipped === 1 ? '' : 'es'} will be skipped.`)
  if (p.settingsNote) warnings.push(p.settingsNote)
  return `<section class="profile-review hw-review" id="hw-preview" aria-label="Review ${label} preset">
    <p class="hw-review-lead"><strong>${label}</strong> · ${esc(p.tag)}. ${esc(p.summary)}</p>
    ${rows.length
      ? `<div class="profile-scroll"${rows.length > 6 ? ' tabindex="0"' : ''}>
        <table aria-label="Changes when applying ${label}"><thead><tr>
          <th scope="col">${rows.length} change${rows.length === 1 ? '' : 's'}</th><th scope="col">Current</th><th scope="col">${label}</th>
        </tr></thead><tbody>${rows.map(r => `<tr>
          <th scope="row"${r.name ? ` title="${esc(r.name)}"` : ''}>${esc(r.label)}${r.note ? `<small>${esc(r.note)}</small>` : ''}</th>
          <td>${esc(r.before)}</td><td>${esc(r.after)}</td>
        </tr>`).join('')}</tbody></table></div>`
      : `<p role="status">${p.active ? 'This preset is already active.' : 'Your current choices match this preset.'}</p>`}
    ${warnings.map(w => `<p class="profile-warn">${esc(w)}</p>`).join('')}
    ${p.settingsAvailable ? '<p>settings.ini is backed up before applying. Restore previous puts both files back.</p>' : ''}
    <div class="profile-actions">
      <button type="button" class="btn sm primary" data-hw-apply="${esc(p.id)}"${disabled ? ' disabled' : ''}>${busy ? 'Applying...' : p.active ? 'Already applied' : 'Apply ' + label}</button>
      <button type="button" class="btn sm ghost" data-action="hw-review"${busy ? ' disabled' : ''}>Cancel</button>
    </div>
  </section>`
}
