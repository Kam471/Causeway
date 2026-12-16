// Shared by the page tests and the production preview. Parse literal assignments only.
// No script commands or environment expressions are evaluated.
import type { SwitchLine, SwitchView } from '../src/types.ts'

const LINE_RX = /^(\s*)(#\s*)?\$env:(LARP_[A-Z0-9_]+)\s*=\s*("[^"]*"|Join-Path\s+\$\w+\s+'[^']*')(.*)$/
const COND_RX = /^(\s*)(#\s*)?if\b[^{}]*\{\s*\$env:(LARP_[A-Z0-9_]+)\s*=\s*("[^"]*"|Join-Path\s+\$\w+\s+'[^']*')(\s*}\s*(?:#.*)?)$/
const HEADER_RX = /^\s*#\s*-{3,}\s*(.*?)\s*-*\s*$/

/** the backend's Daily::parse and default_of, enough of it for these tests */
export function parse(text: string): SwitchView[] {
  const out: SwitchView[] = []
  let section = ''
  const lines = text.split(/\r\n|\n|\r/)
  lines.forEach((raw, index) => {
    const m = LINE_RX.exec(raw) ?? COND_RX.exec(raw)
    if (!m) {
      const h = HEADER_RX.exec(raw)
      if (h) section = h[1]
      return
    }
    const note = m[5].replace(/^\s*}/, '').replace(/^\s*#\s*/, '').trim()
    const line: SwitchLine = { index, off: !!m[2], val: m[4], note }
    const have = out.find(s => s.name === m[3])
    if (have) {
      if (!have.note && note) have.note = note
      have.lines.push(line)
    } else {
      out.push({ name: m[3], note, section, lines: [line], def: { on: false, val: '' }, eff: { on: false, val: '' }, overridden: false })
    }
  })
  for (const s of out) {
    const enabled = s.lines.filter(l => !l.off)
    const [primary, fallback] = enabled
    if (s.name === 'LARP_SHADER_REPLACE' && enabled.length === 2) {
      s.shaderAuto = primary.val.startsWith('Join-Path ') && fallback.val === '"0"'
        && lines[primary.index].trimStart().startsWith('if (Test-Path (' + primary.val + ')) {')
        && lines[fallback.index].trimStart().startsWith('if (-not $env:LARP_SHADER_REPLACE) {')
    }
    const active = s.shaderAuto ? primary : enabled.at(-1)
    s.def = active ? { on: true, val: active.val } : { on: false, val: s.lines[0].val }
    s.eff = { ...s.def }
  }
  return out
}
