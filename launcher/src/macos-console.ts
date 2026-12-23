// The Mac console shows a tail of the current Wine or Metal log. Levels are
// inferred from the text only; nothing here writes to the log or the settings.
export type LogLevel = 'info' | 'warn' | 'error'
export type LogLine = { text: string; level: LogLevel }
export type LogFilter = 'all' | 'info' | 'warn' | 'error'
export type LogKind = 'wine' | 'metal' | 'placeholder'

const WINE_LEVEL = /^(?:[0-9a-f]+:)?(err|error|fatal|panic|warn|warning|fixme|trace|info):/i
const ERROR_TOKEN = /\b(?:ERROR|ERR|FATAL|PANIC)\b/
const WARN_TOKEN = /\b(?:WARN|WARNING)\b/
const ERROR_WORD = /\b(?:error|errors|failed|failure|fatal|panic)\b(?!\s*=)/i
const WARN_WORD = /\b(?:warn|warnings?)\b(?!\s*=)/i
const NEGATED = /\bno\s+(?:errors?|warnings?)\b/i

export function classifyLogLine(raw: string): LogLevel {
  const line = raw.trimStart()
  if (!line) return 'info'
  const wine = WINE_LEVEL.exec(line)?.[1]?.toLowerCase()
  if (wine === 'err' || wine === 'error' || wine === 'fatal' || wine === 'panic') return 'error'
  if (wine === 'warn' || wine === 'warning') return 'warn'
  if (wine) return 'info'
  if (NEGATED.test(line)) return 'info'
  if (ERROR_TOKEN.test(line) || ERROR_WORD.test(line)) return 'error'
  if (WARN_TOKEN.test(line) || WARN_WORD.test(line)) return 'warn'
  return 'info'
}

export function splitLog(text: string): LogLine[] {
  if (!text) return []
  const rows = text.split(/\r?\n/)
  if (rows.length > 1 && rows[rows.length - 1] === '') rows.pop()
  return rows.map(text => ({ text, level: classifyLogLine(text) }))
}

export function consoleCounts(lines: LogLine[]) {
  const counts = { all: lines.length, info: 0, warn: 0, error: 0 }
  for (const line of lines) counts[line.level]++
  return counts
}

export function shownLogIndices(lines: LogLine[], filter: LogFilter, query: string): number[] {
  const needle = query.trim().toLowerCase()
  const shown: number[] = []
  for (let index = 0; index < lines.length; index++) {
    const line = lines[index]!
    if (filter !== 'all' && line.level !== filter) continue
    if (needle && !line.text.toLowerCase().includes(needle)) continue
    shown.push(index)
  }
  return shown
}

const MAX_RENDERED = 4000
const FILTERS: LogFilter[] = ['all', 'info', 'warn', 'error']

export function setupConsole() {
  const output = document.getElementById('output') as HTMLElement
  const search = document.getElementById('console-search') as HTMLInputElement
  const status = document.getElementById('console-count') as HTMLElement
  const copy = document.getElementById('console-copy') as HTMLButtonElement
  const prev = document.getElementById('console-prev-error') as HTMLButtonElement
  const next = document.getElementById('console-next-error') as HTMLButtonElement
  const levels = document.getElementById('console-levels') as HTMLElement
  const follow = document.getElementById('follow') as HTMLInputElement

  let lines: LogLine[] = []
  let shown: number[] = []
  let filter: LogFilter = 'all'
  let query = ''
  let kind: LogKind = 'placeholder'
  let lastText = '\u0000'
  let message = ''

  function pillCount(id: string, value: number) {
    const node = document.getElementById(id)
    if (node) node.textContent = String(value)
  }

  function baseStatus() {
    if (!lines.length) return 'No log yet.'
    const counts = consoleCounts(lines)
    const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`
    const totals = `${plural(counts.warn, 'warning', 'warnings')} · ${plural(counts.error, 'error', 'errors')}`
    const filtered = filter !== 'all' || !!query.trim()
    if (filtered) {
      const cap = shown.length > MAX_RENDERED ? ` · latest ${MAX_RENDERED.toLocaleString()} drawn` : ''
      return `${shown.length} of ${counts.all} lines · ${totals}${cap}`
    }
    return `${plural(counts.all, 'line', 'lines')} · ${totals}`
  }

  function announce(text: string) {
    message = text
    status.textContent = text
  }

  function syncControls() {
    const has = lines.length > 0
    search.disabled = !has
    copy.disabled = !has || !shown.length
    const jumpable = has && shown.some(index => lines[index]!.level !== 'info')
    prev.disabled = !jumpable
    next.disabled = !jumpable
    for (const button of levels.querySelectorAll<HTMLButtonElement>('button[data-console-filter]')) {
      button.disabled = !has
      button.setAttribute('aria-pressed', String(button.dataset.consoleFilter === filter))
    }
    const counts = consoleCounts(lines)
    pillCount('console-count-all', counts.all)
    pillCount('console-count-info', counts.info)
    pillCount('console-count-warn', counts.warn)
    pillCount('console-count-error', counts.error)
  }

  function appendHighlighted(span: HTMLElement, text: string, needle: string) {
    const lower = text.toLowerCase()
    if (!needle || lower.length !== text.length) {
      span.textContent = text
      return
    }
    let start = 0
    for (;;) {
      const at = lower.indexOf(needle, start)
      if (at < 0) break
      if (at > start) span.append(text.slice(start, at))
      const mark = document.createElement('mark')
      mark.textContent = text.slice(at, at + needle.length)
      span.append(mark)
      start = at + needle.length
    }
    if (start < text.length || !span.childNodes.length) span.append(text.slice(start))
  }

  function paint(reason: 'text' | 'view') {
    shown = kind === 'placeholder' ? [] : shownLogIndices(lines, filter, query)
    const visible = shown.length > MAX_RENDERED ? shown.slice(-MAX_RENDERED) : shown
    const needle = query.trim().toLowerCase()
    const fragment = document.createDocumentFragment()
    for (const index of visible) {
      const line = lines[index]!
      const span = document.createElement('span')
      span.className = 'log-line'
      span.dataset.level = line.level
      span.dataset.line = String(index)
      if (needle) appendHighlighted(span, line.text, needle)
      else span.textContent = line.text
      fragment.append(span)
    }
    output.replaceChildren(fragment)
    syncControls()
    status.textContent = message || baseStatus()
    if (reason === 'view') output.scrollTop = 0
    else if (kind === 'metal') output.scrollTop = 0
    else if (follow.checked) output.scrollTop = output.scrollHeight
  }

  function jump(direction: 1 | -1) {
    if (!lines.length) {
      announce('No log lines yet.')
      return
    }
    let errors = true
    let rows = Array.from(output.querySelectorAll<HTMLElement>('.log-line[data-level="error"]'))
    if (!rows.length) {
      errors = false
      rows = Array.from(output.querySelectorAll<HTMLElement>('.log-line[data-level="warn"]'))
    }
    if (!rows.length) {
      const counts = consoleCounts(lines)
      if ((filter !== 'all' || query.trim()) && counts.warn + counts.error > 0) {
        announce('No error in the shown lines. Clear the search or choose All.')
      } else {
        announce('No error or warning in this log.')
      }
      return
    }
    const boxTop = output.getBoundingClientRect().top
    const offset = (row: HTMLElement) => row.getBoundingClientRect().top - boxTop + output.scrollTop
    const top = output.scrollTop + 24
    let target: HTMLElement | undefined
    if (direction === 1) target = rows.find(row => offset(row) > top + 2) ?? rows[0]
    else target = [...rows].reverse().find(row => offset(row) < top - 2) ?? rows[rows.length - 1]
    if (!target) return
    const position = rows.indexOf(target) + 1
    for (const row of output.querySelectorAll('.log-line.is-jumped')) row.classList.remove('is-jumped')
    target.classList.add('is-jumped')
    follow.checked = false
    output.scrollTop = Math.max(0, offset(target) - 24)
    announce(`${errors ? 'Error' : 'Warning'} ${position} of ${rows.length}`)
  }

  function legacyCopy(text: string) {
    const area = document.createElement('textarea')
    area.value = text
    area.setAttribute('readonly', '')
    area.setAttribute('aria-hidden', 'true')
    area.style.position = 'fixed'
    area.style.opacity = '0'
    document.body.append(area)
    area.select()
    let ok = false
    try { ok = document.execCommand('copy') } catch { ok = false }
    area.remove()
    return ok
  }

  function copyShown() {
    if (!shown.length) {
      announce('No lines to copy.')
      return
    }
    const text = shown.map(index => lines[index]!.text).join('\n') + '\n'
    const count = shown.length
    const done = () => announce(`Copied ${count} ${count === 1 ? 'line' : 'lines'}.`)
    const failed = () => {
      if (legacyCopy(text)) done()
      else announce('Could not copy. Select the log text and copy it.')
    }
    if (navigator.clipboard?.writeText) {
      navigator.clipboard.writeText(text).then(done, failed)
    } else failed()
  }

  function viewChanged() {
    if (filter !== 'all' || query.trim()) follow.checked = false
    message = ''
    paint('view')
  }

  levels.addEventListener('click', event => {
    const button = (event.target as Element).closest<HTMLButtonElement>('button[data-console-filter]')
    if (!button || button.disabled) return
    const next = button.dataset.consoleFilter
    if (!next || !FILTERS.includes(next as LogFilter) || next === filter) return
    filter = next as LogFilter
    viewChanged()
  })
  search.addEventListener('input', () => {
    query = search.value
    viewChanged()
  })
  search.addEventListener('keydown', event => {
    if (event.key !== 'Escape' || !search.value) return
    event.preventDefault()
    event.stopPropagation()
    search.value = ''
    query = ''
    viewChanged()
  })
  prev.addEventListener('click', () => jump(-1))
  next.addEventListener('click', () => jump(1))
  copy.addEventListener('click', copyShown)

  document.addEventListener('keydown', event => {
    const section = document.getElementById('console')
    if (!section || section.hidden) return
    if (document.querySelector('dialog[open]')) return
    const meta = event.metaKey || event.ctrlKey
    if (meta && !event.altKey && event.key.toLowerCase() === 'f') {
      event.preventDefault()
      search.focus()
      search.select()
      return
    }
    if (event.key === 'F8' && !meta && !event.altKey) {
      event.preventDefault()
      jump(event.shiftKey ? -1 : 1)
    }
  })

  return {
    show(text: string, nextKind: LogKind, placeholder: boolean) {
      const kindNow: LogKind = placeholder ? 'placeholder' : nextKind
      if (text === lastText && kindNow === kind) return
      lastText = text
      kind = kindNow
      lines = placeholder ? [] : splitLog(text)
      message = ''
      if (placeholder) {
        output.replaceChildren()
        output.textContent = text
        shown = []
        syncControls()
        status.textContent = baseStatus()
        return
      }
      paint('text')
    },
  }
}
