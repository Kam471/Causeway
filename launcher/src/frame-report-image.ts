// Static local report. Use the same mark and palette as the launcher, with
// a larger scale for the text so it stays legible on a phone.
import { reportCaption, type FrameReport } from './frame-report.ts'

const ink = '#f6f7ff', muted = '#b5c5dd', navy = '#0e1627', line = '#2b3950'
const coral = '#ff9a83', aqua = '#69dccd'
const ms = (n: number | null) => n == null ? '—' : n.toFixed(1) + ' ms'
const seconds = (v: number) => v < 1 ? '<1 s' : v < 90 ? Math.round(v) + ' s' : Math.round(v / 60) + ' min'
const metrics = (r: FrameReport, sizes: boolean, change: boolean) => [
  ['Render p95 / p99', ms(r.render95) + ' / ' + ms(r.render99)],
  ['Base frames over 50 ms', r.slow == null ? '—' : r.slow.toFixed(2) + '%'],
  ['Submission p95 / p99', r.output95 == null ? '—' : ms(r.output95) + ' / ' + ms(r.output99)],
  ['Gaps over 1½ intervals', r.late ? r.late.fraction.toFixed(2) + '%  (> ' + Number(r.late.ms.toFixed(2)) + ' ms)' : '—'],
  ...(change ? [['Gap change median / p95', r.change ? ms(r.change.median) + ' / ' + ms(r.change.p95) : '—']] : []),
  ['Reflex PC', r.pcMs == null ? '—' : ms(r.pcMs) + '  ·  ' + r.pcWindows + (r.pcWindows === 1 ? ' window' : ' windows')],
  ['Least VRAM headroom', r.headroom == null ? '—' : r.headroom.toLocaleString('en-US') + ' MiB'],
  ...(sizes ? [
    [r.sizes?.changed ? 'Last output → window' : 'Output → window', r.sizes ? r.sizes.output + ' → ' + r.sizes.client : '—'],
    ['Scaled down', r.sizes ? r.sizes.scaled.toLocaleString('en-US') + ' of ' + r.sizes.samples.toLocaleString('en-US') + (r.sizes.samples === 1 ? ' sample' : ' samples') : '—'],
  ] : []),
]

export function paintFrameReport(reports: FrameReport[]): HTMLCanvasElement {
  if (!reports.length || reports.length > 2) throw Error('Select one or two recorded runs.')
  const canvas = document.createElement('canvas')
  const compare = reports.length === 2
  const sizes = reports.some(r => r.sizes)
  const change = reports.some(r => r.change || r.chart === 'Mean gap change')
  const extra = (sizes ? 108 : 0) + (change ? 54 : 0)
  const width = compare ? 1584 : 970, height = 1116 + extra + (change ? 27 : 0), pad = 48, gutter = 30
  canvas.width = width
  canvas.height = height
  canvas.setAttribute('aria-label', reportCaption(reports))
  canvas.setAttribute('role', 'img')
  const ctx = canvas.getContext('2d', { alpha: false })
  if (!ctx) throw Error('Image preview unavailable.')
  const text = (value: string, x: number, y: number, size: number, color = ink, weight = 500,
    align: CanvasTextAlign = 'left', maxWidth = width - 2 * pad) => {
    ctx.fillStyle = color
    ctx.textAlign = align
    ctx.font = weight + ' ' + size + 'px "Segoe UI", Arial, sans-serif'
    ctx.fillText(value, x, y, maxWidth)
  }
  const box = (x: number, y: number, w: number, h: number, color: string, r = 0) => {
    ctx.fillStyle = color
    ctx.beginPath()
    ctx.roundRect(x, y, w, h, r)
    ctx.fill()
  }
  box(0, 0, width, height, navy)
  const sun = ctx.createLinearGradient(pad, 46, pad, 112)
  sun.addColorStop(0, '#ffd580')
  sun.addColorStop(1, '#fd456f')
  ctx.save()
  ctx.beginPath()
  ctx.arc(pad + 32, 78, 32, 0, 2 * Math.PI)
  ctx.clip()
  ctx.fillStyle = sun
  ctx.fillRect(pad, 46, 64, 64)
  ctx.lineWidth = 6
  ctx.strokeStyle = navy
  ctx.beginPath()
  ctx.moveTo(pad, 85)
  ctx.quadraticCurveTo(pad + 21, 65, pad + 68, 78)
  ctx.stroke()
  for (let i = 0; i < 4; i++) box(pad, 85 + i * 8, 64, 3, navy)
  ctx.restore()
  text('Causeway', pad + 81, 91, 42, ink, 800)
  text(compare ? 'SESSION COMPARISON' : 'SESSION REPORT', width - pad, 86, 20, muted, 700, 'right')
  box(pad, 137, width - pad * 2, 1, line)

  const w = (width - 2 * pad - gutter * (reports.length - 1)) / reports.length
  // A comparison always uses the same scale for both runs.
  const max = Math.max(...reports.flatMap(s => s.trend.map(v => v ?? 0)), 1)
  const step = max <= 10 ? 1 : max <= 50 ? 5 : 10
  const limit = Math.max(reports[0].unit === '%' ? 100 : 1, Math.ceil(max / step) * step)
  reports.forEach((r, i) => {
    const x = pad + i * (w + gutter), end = x + w, accent = i === 0 ? coral : aqua
    const lane = compare ? (i ? 'B   /   COMPARISON' : 'A   /   BASELINE') : 'UNDER LOAD'
    text(lane, x, 187, 19, accent, 700)
    text(seconds(r.seconds) + '   ·   ' + r.frames.toLocaleString('en-US') + ' frames', end, 187, 20, muted, 500, 'right', w - 260)
    text(r.mode, x, 242, 39, ink, 700, 'left', w - 238)
    text(r.cap ? 'Start cap ' + r.cap + ' FPS' : 'Start cap unknown', end, 239, 22, muted, 500, 'right')
    box(x, 274, w, 150, '#17243a', 20)
    const mid = x + w / 2
    box(mid, 299, 1, 100, '#384860')
    for (const [j, val] of [r.base, r.reported].entries()) {
      const at = x + w * j / 2 + 28
      text(val.toFixed(1), at, 352, 62, j ? ink : accent, 700, 'left', w / 2 - 50)
      text(j ? 'Reported FPS' : 'Base FPS', at, 391, 24, muted)
    }
    text(r.chart + ' by time window', x, 476, 24, ink, 600, 'left', w - 165)
    const slices = r.trend
    const hasTrend = slices.length > 0 && slices.some(v => v != null)
    if (hasTrend) {
      text('0 – ' + limit + r.unit, end, 476, 20, muted, 500, 'right')
      box(x, 503, w, 1, line)
      box(x, 559, w, 1, line)
      const unit = w / slices.length
      for (const [k, v] of slices.entries()) {
        if (v == null) continue
        const h = Math.max(2, Math.min(112, 112 * v / limit))
        box(x + k * unit, 615 - h, unit - Math.min(4, unit * 0.18), h, accent, Math.min(3, unit / 5, h / 2))
      }
    } else text('Per-window readings unavailable', x, 559, 23, muted)
    box(x, 615, w, 1, line)
    metrics(r, sizes, change).forEach(([label, value], j) => {
      const y = 666 + 54 * j
      text(label, x, y, 23, muted, 500, 'left', w * .49)
      text(value, end, y, 24, ink, 600, 'right', w * .5)
      box(x, y + 18, w, 1, line)
    })
  })
  const lines = [
    'Focused samples after 1 min at ≥85% GPU. Empty columns have no usable samples.',
    'Reported FPS includes generated frames. Direct gaps use CPU submission times.',
    'Gap thresholds use the starting cap and multiplier. Reflex averages window medians.',
    ...(change ? ['Gap change compares neighbouring submission intervals. Smaller is steadier.'] : []),
    compare ? 'Routes may differ. Display and input device delays are outside the measurements.' :
      'Display and input device delays are outside the measurements.',
  ]
  lines.forEach((s, i) => text(s, pad, 1000 + extra + i * 27, 20, muted, 500, 'left', width - 2 * pad))
  return canvas
}

export function previewFrameReport(reports: FrameReport[], trigger: HTMLElement): void {
  const canvas = paintFrameReport(reports)
  const dialog = document.createElement('dialog')
  dialog.className = 'cw-png-preview'
  dialog.setAttribute('aria-label', 'Session image')
  dialog.innerHTML = `<header><h2>Session image</h2>
    <button type="button" class="btn ghost" data-png="close" aria-label="Close report">×</button></header>
    <div class="cw-png-stage"></div>
    <footer><span role="status">Only the figures shown here will be saved. Nothing is uploaded.</span>
    <button type="button" class="btn ghost" data-png="copy">Copy image</button>
    <button type="button" class="btn primary" data-png="save" disabled>Save PNG</button></footer>`
  dialog.querySelector('.cw-png-stage')!.append(canvas)
  const note = dialog.querySelector<HTMLElement>('[role=status]')!
  const copy = dialog.querySelector<HTMLButtonElement>('[data-png=copy]')!
  const save = dialog.querySelector<HTMLButtonElement>('[data-png=save]')!
  copy.hidden = typeof ClipboardItem === 'undefined' || !navigator.clipboard?.write
  copy.disabled = true
  dialog.addEventListener('close', () => {
    dialog.remove()
    if (trigger.isConnected) trigger.focus({ preventScroll: true })
  }, { once: true })
  dialog.querySelector<HTMLButtonElement>('[data-png=close]')!.onclick = () => dialog.close()
  document.body.append(dialog)
  try {
    dialog.showModal()
    canvas.toBlob(blob => {
      if (!dialog.open) return
      if (!blob) {
        note.textContent = 'Image encoding failed. Close the preview and try again.'
        return
      }
      save.disabled = copy.disabled = false
      save.onclick = () => {
        const url = URL.createObjectURL(blob)
        const link = document.createElement('a')
        link.href = url
        link.download = reports.length > 1 ? 'causeway-comparison.png' : 'causeway-session.png'
        try {
          link.click()
          note.textContent = 'PNG download requested.'
        } finally {
          window.setTimeout(() => URL.revokeObjectURL(url), 30000)
        }
      }
      copy.onclick = async () => {
        copy.disabled = true
        try {
          await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })])
          note.textContent = 'Image copied.'
        } catch {
          note.textContent = 'Clipboard unavailable. Use Save PNG instead.'
        } finally {
          copy.disabled = false
        }
      }
    }, 'image/png')
  } catch (e) {
    dialog.remove()
    throw e
  }
}
