// Headless screenshots of the launcher with mocked tauri data. Usage: node tools/preview/shoot.mjs <outdir>
import { createRequire } from 'node:module'
import { spawn, execSync } from 'node:child_process'
import { readFileSync, mkdirSync } from 'node:fs'
import net from 'node:net'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const require = createRequire(import.meta.url)
let chromium
try { ({ chromium } = require('playwright')) } catch {
  const root = process.env.PLAYWRIGHT_DIR || 'node_modules'; // any dir holding a playwright install
  ;({ chromium } = require(path.join(root, 'playwright')))
}
const here = path.dirname(fileURLToPath(import.meta.url))
const app = path.resolve(here, '..', '..')
const out = process.argv[2] ?? path.join(here, 'out')
mkdirSync(out, { recursive: true })

const port = await new Promise(r => { const s = net.createServer().listen(0, '127.0.0.1', () => { const p = s.address().port; s.close(() => r(p)) }) })
const vite = spawn(process.execPath, [path.join(app, 'node_modules', 'vite', 'bin', 'vite.js'), '--host', '127.0.0.1', '--port', String(port), '--strictPort'], { cwd: app, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true })
const stop = () => { try { execSync(`taskkill /PID ${vite.pid} /T /F`, { stdio: 'ignore' }) } catch {} }
process.on('exit', stop)
await new Promise((res, rej) => {
  const t = setTimeout(() => rej(new Error('vite did not start')), 60000)
  vite.stdout.on('data', d => { if (String(d).includes('Local') || String(d).includes('ready')) { clearTimeout(t); res() } })
  vite.on('exit', () => rej(new Error('vite exited')))
})

const mock = readFileSync(path.join(here, 'mock.js'), 'utf8')
const ids = [...readFileSync(path.join(app, 'src', 'achievements.ts'), 'utf8').matchAll(/\{ id: '([^']+)'/g)].map(m => m[1]).slice(1, 10)
const unlocked = Object.fromEntries(ids.map((id, i) => [id, { at: new Date(Date.now() - i * 864e5).toISOString(), source: 'auto' }]))
const errors = []
const browser = await chromium.launch({ headless: true, executablePath: process.env.PW_CHROME || undefined /* e.g. ms-playwright/chromium_headless_shell-1255/.../chrome-headless-shell.exe */ })
const seed = (onboarded) => `
  try {
    localStorage.clear();
    ${onboarded ? `localStorage.setItem('causeway.onboarded','1');localStorage.setItem('causeway.welcome.v2','1');
    localStorage.setItem('causeway.seen', JSON.stringify({version:'0.1.0',build:'ab-1230',names:[]}));
    localStorage.setItem('causeway.achievements', ${JSON.stringify(JSON.stringify({ version: 1, unlocked, links: {}, seen: [] }))});` : ''}
  } catch {}`
async function open(onboarded) {
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2 })
  const page = await ctx.newPage()
  page.on('console', m => { if (m.type() === 'error' || m.type() === 'warning') errors.push(`[${m.type()}] ${m.text()}`) })
  page.on('pageerror', e => errors.push('[pageerror] ' + e.message))
  await page.addInitScript(mock)
  await page.addInitScript(seed(onboarded))
  await page.goto(`http://127.0.0.1:${port}/`)
  await page.waitForSelector('#app-frame, .nav-item', { timeout: 20000 })
  await page.waitForTimeout(1500)
  return { ctx, page }
}
const shot = (page, name) => page.screenshot({ path: path.join(out, `launcher-${name}.png`) })
const nav = async (page, id) => { await page.click(`#tab-${id}`); await page.waitForTimeout(1200) }

try {
  let { ctx, page } = await open(true)
  // 1 home
  await shot(page, '1-home')
  // 2 adjust before you play
  await page.click('[data-action="home-more"]')
  await page.waitForTimeout(600)
  await page.evaluate(() => (document.querySelector('#cw-mp') ?? document.querySelector('.cw-adjust'))?.scrollIntoView({ block: 'center' }))
  await page.waitForTimeout(400)
  await shot(page, '2-home-adjust')
  await nav(page, 'switches'); await shot(page, '3-switches')
  await nav(page, 'achievements'); await shot(page, '4-achievements')
  await nav(page, 'friends'); await page.waitForTimeout(1500); await shot(page, '5-friends')
  await nav(page, 'setup'); await page.waitForTimeout(1500); await shot(page, '6-pc-setup')
  await nav(page, 'settings'); await page.waitForTimeout(800)
  await page.evaluate(() => document.querySelector('.addons, [class*="addon"]')?.scrollIntoView({ block: 'start' }))
  await page.waitForTimeout(400); await shot(page, '7-settings-addons')
  await page.evaluate(() => document.querySelector('#prep-state')?.scrollIntoView({ block: 'center' }))
  await page.waitForTimeout(300); await shot(page, '9-settings-shaders')
  await page.evaluate(() => document.querySelector('[data-pref="notify"]')?.scrollIntoView({ block: 'center' }))
  await page.waitForTimeout(300); await shot(page, '10-settings-notify')
  // 11 support report preview, 12 prepare shaders window before play
  await page.click('button[data-action="report"]'); await page.waitForTimeout(800); await shot(page, '11-report')
  await page.keyboard.press('Escape'); await page.waitForTimeout(300)
  await nav(page, 'play')
  await page.evaluate(() => { window.__PREP_MS = 9000 })
  await page.click('.cw-hero-play'); await page.waitForTimeout(4600); await shot(page, '12-prepare-shaders')
  await page.waitForTimeout(5000)
  await nav(page, 'setup'); await page.click('#pc-apply-all'); await page.waitForTimeout(200); await page.click('#pc-apply-all'); await page.waitForTimeout(1200); await shot(page, '13-pc-fix-all')
  await ctx.close()
  // 8 intro
  ;({ ctx, page } = await open(false))
  await page.waitForTimeout(1200)
  await shot(page, '8-intro')
  await ctx.close()
} finally {
  await browser.close()
  stop()
}
console.log(errors.length ? 'console problems:\n' + [...new Set(errors)].join('\n') : 'no console errors')
