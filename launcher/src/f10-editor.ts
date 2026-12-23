import {
  category, caution, changed, edits, isBoolChoice, menuLabel, pick, ratePreview, resolveDefault,
  visible, type Output, type MenuChoice, type MenuFilter, type MenuPick,
} from './f10-choices.ts'
import './f10-editor.css'

interface Editor {
  host: HTMLElement
  output: Output
  rows: MenuChoice[]
  /** An explicit launcher choice can take priority over the saved row. */
  fixed?: (row: MenuChoice) => string
  guidance?: (row: MenuChoice, value: string | null) => string
  saveProblem?: () => string
  fallback: (name: string) => string
  save: (changes: MenuPick[]) => Promise<boolean>
  closed: (saved: boolean) => void
}

const escape = (value: string) => value.replace(/[&<>"']/g, c => ({
  '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
})[c]!)

const filters: MenuFilter[] = ['All', 'Display', 'Picture', 'Controls', 'Overrides', 'Changes']

export function openF10(opts: Editor): void {
  const dialog = document.createElement('dialog')
  dialog.className = 'f10-editor'
  dialog.setAttribute('aria-labelledby', 'f10-title')
  dialog.setAttribute('aria-describedby', 'f10-about')
  dialog.innerHTML = `
    <header>
      <div><h2 id="f10-title">In-game settings</h2>
      <p id="f10-about">Choices apply at your next start. Your profile stays unchanged.</p></div>
      <button type="button" class="btn ghost" aria-label="Close in-game settings" data-f10="close">×</button>
    </header>
    <div class="f10-tools">
      <input id="f10-find" type="search" aria-label="Find a setting" placeholder="Find a setting…" autocomplete="off" autofocus>
      <div role="group" aria-label="Show settings">
        ${filters.map(f => `<button type="button" class="btn sm ghost" data-filter="${f}">${f}</button>`).join('')}
      </div>
    </div>
    <div id="f10-list" role="region" aria-label="In-game settings choices" tabindex="0"></div>
    <footer>
      <div><strong id="f10-count" role="status"></strong><p id="f10-info"></p></div>
      <button type="button" class="btn sm ghost" data-f10="back">Cancel</button>
      <button type="button" class="btn sm primary" data-f10="next">Review</button>
    </footer>`
  const get = <T extends HTMLElement = HTMLElement>(s: string) => dialog.querySelector<T>(s)!
  const list = get('#f10-list')
  const find = get<HTMLInputElement>('#f10-find')
  const tools = get('.f10-tools')
  const back = get<HTMLButtonElement>('[data-f10=back]')
  const next = get<HTMLButtonElement>('[data-f10=next]')
  const close = get<HTMLButtonElement>('[data-f10=close]')
  const draft = new Map<string, string>()
  let filter: MenuFilter = 'All'
  let step: 'browse' | 'review' | 'discard' = 'browse'
  let resume: 'browse' | 'review' = 'browse'
  let busy = false
  let saved = false
  let failed = false
  let position = 0

  function resolvedFor(row: MenuChoice) {
    return resolveDefault(row, row.variable ? opts.fallback(row.variable) : '')
  }

  function label(row: MenuChoice, value: string | null): string {
    if (value !== 'default') return menuLabel(row.key, value)
    return resolvedFor(row).label
  }

  function card(row: MenuChoice, advice: string): string {
    const value = draft.get(row.key) ?? row.selected
    const resolved = resolvedFor(row)
    const previous = label(row, row.selected)
    const duplicate = row.repeated ? ' · Last of multiple entries' : ''
    const lock = opts.fixed?.(row)
    const note = [lock && 'Launcher takes priority · ' + lock,
      opts.guidance?.(row, value) || advice || caution(row.key, value)].filter(Boolean).join(' · ')
    const summary = row.selected === 'default' ? previous : 'Saved · ' + previous
    const diff = changed(row, draft)
    const light = row.key === 'ds_lightbar' && value && ['blue', 'red', 'amber', 'magenta', 'white', 'dynamic', 'off'].includes(value)
      ? `<span class="f10-light f10-light-${value}" aria-hidden="true"></span>` : ''
    const choices = ['default', ...row.choices]
    const index = opts.rows.indexOf(row)
    const boolKnown = isBoolChoice(row) && (resolved.token === 'on' || resolved.token === 'off') && row.selected !== null
    let control = ''
    if (step !== 'browse') {
      control = `<div class="f10-new"><strong>→ ${escape(label(row, value))}</strong>
        ${step === 'review' && !failed ? `<button type="button" class="btn sm ghost" data-f10-remove="${index}" aria-label="Remove change to ${escape(row.label)}"${busy ? ' disabled' : ''}>Remove</button>` : ''}
      </div>`
    } else if (boolKnown) {
      const effective = value === 'default' ? resolved.token! : value
      const overridden = value !== 'default'
      control = `<div class="f10-bool-wrap">
        <div class="segmented f10-bool" role="group" aria-labelledby="f10-label-${index}" aria-describedby="f10-saved-${index}${note ? ` f10-note-${index}` : ''}">
          <button type="button" class="seg-btn" data-f10-bool="${index}" data-f10-val="off" aria-pressed="${effective === 'off'}">Off</button>
          <button type="button" class="seg-btn" data-f10-bool="${index}" data-f10-val="on" aria-pressed="${effective === 'on'}">On</button>
        </div>
        ${overridden ? `<button type="button" class="btn sm ghost f10-reset" data-f10-bool="${index}" data-f10-val="default" title="Reset to ${escape(resolved.label)}">Reset</button>` : ''}
      </div>`
    } else {
      control = `<select aria-labelledby="f10-label-${index}" aria-describedby="f10-saved-${index}${note ? ` f10-note-${index}` : ''}" data-f10-row="${index}">
        ${row.selected === null ? `<option value=""${value === null ? ' selected' : ''}>Keep unrecognized value</option>` : ''}
        ${choices.map(v => `<option value="${escape(v)}"${v === value ? ' selected' : ''}>${escape(label(row, v))}</option>`).join('')}
      </select>`
    }
    return `<div class="f10-item${diff ? ' edited' : ''}">
      <div class="f10-label"><strong id="f10-label-${index}">${escape(row.label)}${light}</strong>
      <small id="f10-saved-${index}">${escape(summary + duplicate)}</small>
      ${note ? `<small id="f10-note-${index}" class="f10-tip">${escape(note)}</small>` : ''}</div>
      ${control}
    </div>`
  }

  function draw(): void {
    const browse = step === 'browse'
    const discard = step === 'discard'
    tools.hidden = !browse
    dialog.classList.toggle('confirming', !browse)
    if (!draft.size && filter === 'Changes') filter = 'All'
    tools.querySelector<HTMLButtonElement>('[data-filter="Changes"]')!.disabled = draft.size === 0
    const rows = visible(opts.rows, draft, browse ? filter : 'Changes', browse ? find.value : '')
    const fixed = opts.fixed
    const effective = fixed ? opts.rows.filter(row => !fixed(row)) : opts.rows
    const timing = ratePreview(effective, draft, opts.output)
    const contents: string[] = []
    const related = ['frame_rate', 'frame_generation', 'frame_generator', 'upscaler']
    const anchor = rows.find(r => related.slice(0, timing.warning ? 4 : 2).includes(r.key))
    const impact = timing.warning || timing.budget
    if (!browse && impact && rows.some(r => related.includes(r.key))) {
      const saved = ratePreview(effective, new Map(), opts.output)
      const before = saved.warning || saved.budget
      const old = before && before !== impact ? `<div><span>Saved</span>${escape(before)}</div>` : ''
      contents.push(`<div role="group" aria-label="Frame timing" class="f10-impact">${old}
        <div${timing.warning ? ' class="warning"' : ''}><span>Next start</span>${escape(impact)}</div></div>`)
    }
    for (const group of ['Display', 'Picture', 'Controls']) {
      const groupRows = rows.filter(r => category(r.key) === group)
      if (!groupRows.length) continue
      contents.push(`<section><h3>${group}</h3>${groupRows.map(row => card(row, browse && row === anchor ? impact : '')).join('')}</section>`)
    }
    list.innerHTML = contents.join('') || '<p class="f10-empty">No matching choices. <button class="btn sm" type="button" data-f10="clear">Show all</button></p>'
    for (const b of tools.querySelectorAll<HTMLElement>('[data-filter]')) b.setAttribute('aria-pressed', String(b.dataset.filter === filter))
    get('#f10-title').textContent = browse ? 'In-game settings' : discard ? 'Discard these edits?' : 'Review in-game changes'
    const intro = opts.fixed
      ? 'Saved choices apply on the next start unless a launcher setting takes priority.'
      : 'Choices apply at your next start. Your profile stays unchanged.'
    get('#f10-about').textContent = failed && discard ? 'Close the editor and check the saved file before trying again.'
      : browse ? intro
      : discard ? 'No file has changed. You can still go back.' : 'Check the new values. Remove a change to keep your saved choice.'
    get('#f10-count').textContent = draft.size ? draft.size + (draft.size === 1 ? ' change' : ' changes') : rows.length + ' of ' + opts.rows.length + ' settings'
    get('#f10-info').textContent = failed ? opts.saveProblem?.() || 'Could not save. Close this window and review the latest settings.'
      : discard ? 'Discarding leaves settings.ini untouched.' : browse ? 'Use Reset on overrides to follow the launcher or default again.'
      : 'A backup stays beside settings.ini. Undo is available after saving.'
    next.disabled = !draft.size || busy || (failed && !discard)
    next.textContent = busy ? 'Saving…' : browse ? 'Review' : discard ? 'Discard' : 'Save changes'
    back.textContent = browse ? 'Cancel' : discard ? 'Keep editing' : 'Back'
    close.disabled = back.disabled = busy
  }

  function go(to: typeof step): void {
    if (step === 'browse') position = list.scrollTop
    step = to
    draw()
    list.scrollTop = to === 'browse' ? position : 0
    if (to === 'browse' && !position) find.focus()
    else if (to === 'discard') back.focus()
    else list.focus()
  }

  function cancel(): void {
    if (busy) return
    if (step === 'discard') return go(resume)
    if (!draft.size) return dialog.close()
    resume = step
    go('discard')
  }

  async function proceed(): Promise<void> {
    if (busy || !draft.size) return
    if (step === 'discard') return dialog.close()
    if (step === 'browse') return go('review')
    if (failed) return
    busy = true
    draw()
    try {
      saved = await opts.save(edits(opts.rows, draft))
      if (saved) dialog.close()
    } catch {
      saved = false
    } finally {
      busy = false
      if (!saved) { failed = true; draw(); back.focus() }
    }
  }

  find.oninput = () => { draw(); list.scrollTop = 0 }
  dialog.onchange = event => {
    event.stopPropagation()
    const select = event.target
    if (!(select instanceof HTMLSelectElement) || step !== 'browse') return
    const index = Number(select.dataset.f10Row)
    const row = opts.rows[index]
    if (!row) return
    pick(row, draft, select.value)
    const top = list.scrollTop
    draw()
    list.scrollTop = top
    const current = get(`[data-f10-row="${index}"]`)
    if (current) current.focus({ preventScroll: true })
    else (list.querySelector('select') ?? find).focus()
  }
  dialog.onclick = event => {
    event.stopPropagation()
    const target = event.target
    if (busy || !(target instanceof Element)) return
    const b = target.closest('button')
    if (!b) return
    if (b.dataset.f10Bool != null && step === 'browse') {
      const index = Number(b.dataset.f10Bool)
      const row = opts.rows[index]
      const val = b.dataset.f10Val
      if (!row || !val) return
      const resolved = resolvedFor(row)
      const token = val === 'default' || (resolved.token && val === resolved.token) ? 'default' : val
      pick(row, draft, token)
      const top = list.scrollTop
      draw()
      list.scrollTop = top
      const focusTarget = list.querySelector<HTMLButtonElement>(`[data-f10-bool="${index}"][data-f10-val="${val === 'default' ? resolved.token : val}"]`)
      focusTarget?.focus({ preventScroll: true })
    } else if (b.dataset.f10Remove != null && step === 'review' && !failed) {
      const row = opts.rows[Number(b.dataset.f10Remove)]
      const index = Array.from(list.querySelectorAll('[data-f10-remove]')).indexOf(b)
      if (!row || index < 0 || !draft.delete(row.key)) return
      if (!draft.size) return go('browse')
      draw()
      const buttons = list.querySelectorAll<HTMLButtonElement>('[data-f10-remove]')
      buttons[Math.min(index, buttons.length - 1)]?.focus()
    } else if (b.dataset.filter || b.dataset.f10 === 'clear') {
      filter = (b.dataset.filter as MenuFilter) ?? 'All'
      if (b.dataset.f10 === 'clear') find.value = ''
      draw()
      list.scrollTop = 0
      if (!b.isConnected) find.focus()
    } else if (b === close) cancel()
    else if (b === back) step === 'review' ? go('browse') : cancel()
    else if (b === next) void proceed()
  }
  dialog.onkeydown = event => {
    event.stopPropagation()
    if (event.key.toLowerCase() === 'f' && (event.ctrlKey || event.metaKey) && step === 'browse') {
      event.preventDefault()
      find.focus()
      find.select()
    }
  }
  dialog.oncancel = event => { event.preventDefault(); cancel() }
  dialog.onclose = () => { dialog.remove(); opts.closed(saved) }
  draw()
  opts.host.append(dialog)
  try { dialog.showModal() } catch (error) { dialog.remove(); throw error }
}
