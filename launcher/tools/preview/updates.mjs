// Check the production UI with synthetic downloads. Never touch the
// Windows install, the network, or the user's real launcher preferences.
import assert from 'node:assert/strict'

function scenario(kind) {
  localStorage.setItem('causeway.onboarded', '1')
  localStorage.setItem('causeway.welcome.v2', '1')
  localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
  if (kind === 'pinned') localStorage.setItem('causeway.update.pin', '0.1.0')
  if (['restart', 'late-game', 'late-review', 'late-prep'].includes(kind)) localStorage.setItem('causeway.update.restartNow', '1')
  if (kind === 'optout') localStorage.setItem('causeway.update.autoInstall', '0')
  if (kind === 'offline') localStorage.setItem('causeway.stayOffline', '1')
  const api = window.__TAURI_INTERNALS__, bridge = api.invoke
  window.upgrades = []
  window.busy = ['playing', 'preparing', 'probe'].includes(kind)
  window.busyChecks = 0
  api.invoke = async (cmd, args) => {
    if (kind === 'custom' && cmd === 'load') return { ...await bridge(cmd, args), manualLayer: true }
    if (kind === 'custom' && cmd === 'layer_update') window.upgrades.push({ cmd, args })
    if (cmd === 'status' && window.busy) {
      window.busyChecks++
      if (kind === 'probe') throw Error('Status not ready')
      return { running: ['playing','interrupted','late-game'].includes(kind), preparing: ['late-prep','preparing'].includes(kind), build: 'ab-1230', srcStamp: '1' }
    }
    if (cmd === 'update_check') {
      window.upgrades.push({ cmd, args })
      // After a channel change the next idle status poll can immediately
      // check again. Give that channel the base fixture's up-to-date
      // response so we never park a second download on resumeTransfer.
      if (kind === 'channel' && args.tests) return bridge(cmd, args)
      return {
        current: '0.1.0', latest: '0.1.1', tag: 'v0.1.1', available: true,
        layer: kind === 'custom' ? { current: 'v55 <b>local</b>', available: false, version: 56, build: 'v56' } : undefined,
        setupName: 'causeway-setup.exe', setupSize: 300, note: null,
        zipName: kind === 'setup' ? '' : 'Causeway-v0.1.1.zip', zipSize: 300,
      }
    }
    if (cmd === 'update_download') {
      window.upgrades.push({ cmd, args })
      if (kind === 'corrupt') throw Error('SHA256 mismatch')
      if (kind.startsWith('late-') && !window.interrupted) {
        window.interrupted = true
        if (kind === 'late-review') {
          const dialog = document.createElement('dialog')
          dialog.id = 'review-in-progress'
          document.body.append(dialog)
          dialog.showModal()
        } else window.busy = true
      }
      if (kind === 'interrupted' && !window.interrupted) {
        window.interrupted = true
        window.busy = true
        throw Error('Background update paused')
      }
      if (kind === 'changing' || kind === 'channel') await new Promise(resolve => { window.resumeTransfer = resolve })
      return 'verified.zip'
    }
    if (cmd === 'update_on_close' || cmd === 'update_install') {
      window.upgrades.push({ cmd, args })
      return
    }
    return bridge(cmd, args)
  }
}

export async function verifyUpdateFlow(browser, url, mock) {
  const test = async kind => {
    const p = await browser.newPage({ viewport: { width: 1024, height: 700 }, reducedMotion: 'reduce' })
    p.setDefaultTimeout(10000)
    const errors = []
    p.on('pageerror', e => errors.push(e.message))
    try {
      await p.route('**/*', r => r.request().url().startsWith(url) ? r.continue() : r.abort())
      await p.addInitScript(mock + '\n;(' + scenario.toString() + ')(' + JSON.stringify(kind) + ')')
      await p.goto(url)
      await p.waitForSelector('#tab-play')
      const commands = () => p.evaluate(() => window.upgrades.map(x => x.cmd))
      const wait = cmd => p.waitForFunction(name => window.upgrades.some(x => x.cmd === name), cmd)
      if (kind === 'custom') {
        await p.click('#tab-updates')
        await p.waitForSelector('#custom-layer-note')
        assert.equal(await p.locator('#update-autoLayer').count(), 0)
        assert.ok(await p.isChecked('#update-autoInstall'))
      }
      if (kind === 'offline') {
        await p.waitForTimeout(2050)
        assert.deepEqual(await commands(), [])
        await p.click('#tab-updates')
        await p.click('#update-offline')
      }
      if (['playing', 'preparing', 'probe'].includes(kind)) {
        await p.waitForFunction(() => window.busyChecks >= 2)
        assert.deepEqual(await commands(), [])
        await p.evaluate(() => { window.busy = false })
      }
      await wait('update_check')
      if (kind === 'interrupted') {
        await p.waitForFunction(() => window.interrupted && window.busyChecks > 0)
        assert.deepEqual(await commands(), ['update_check', 'update_download'])
        assert.equal(await p.locator('.cw-update-banner').count(), 0)
        await p.evaluate(() => { window.busy = false })
      }
      if (kind.startsWith('late-')) {
        await wait('update_download')
        if (kind === 'late-review') {
          await p.waitForSelector('#review-in-progress[open]')
          await p.waitForTimeout(1800)
        } else await p.waitForFunction(() => window.busyChecks >= 2)
        assert.deepEqual(await commands(), ['update_check', 'update_download'])
        await p.evaluate(() => {
          window.busy = false
          document.querySelector('#review-in-progress')?.close()
        })
        await wait('update_install')
        assert.deepEqual(await commands(), ['update_check', 'update_download', 'update_check', 'update_download', 'update_install'])
        const latest = await p.evaluate(() => window.upgrades.slice(-2))
        assert.equal(latest[0].args.expected, '0.1.1')
        assert.equal(latest[1].args.path, 'verified.zip')
      } else if (kind === 'setup' || kind === 'pinned' || kind === 'optout') {
        await p.click('#tab-updates')
        await p.waitForSelector('#cw-update-row [data-cw-update="download"]')
        assert.deepEqual(await commands(), ['update_check'])
      } else if (['changing', 'corrupt', 'channel'].includes(kind)) {
        await wait('update_download')
        await p.click('#tab-updates')
        if (kind === 'channel') {
          await p.click('#update-advanced summary')
          await p.click('#update-tests')
          await p.evaluate(() => window.resumeTransfer())
          await p.waitForFunction(() => window.upgrades.some(x => x.cmd === 'update_check' && x.args.tests))
          await p.waitForSelector('#cw-update-row [data-cw-update="check"]')
        } else if (kind === 'changing') {
          await p.click('#update-autoInstall')
          await p.evaluate(() => window.resumeTransfer())
          await p.waitForSelector('#cw-update-row [data-cw-update="download"]')
        } else {
          await p.waitForSelector('#cw-update-row .cw-addon-err')
        }
        if (kind === 'corrupt') {
          assert.deepEqual(await commands(), ['update_check', 'update_download'])
        } else {
          const events = await p.evaluate(() => window.upgrades)
          assert.deepEqual(events.slice(0, 3).map(x => x.cmd), ['update_check', 'update_download', 'update_on_close'])
          assert.equal(events[2].args.path, null)
          assert.ok(events.every(x => x.cmd !== 'update_install' && (x.cmd !== 'update_on_close' || !x.args.path)))
          if (kind === 'channel') {
            assert.deepEqual(events.filter(x => x.cmd === 'update_check').map(x => x.args.tests), [false, true])
            assert.equal(events.filter(x => x.cmd === 'update_download').length, 1)
          }
        }
      } else if (kind === 'restart') {
        await wait('update_install')
        assert.deepEqual(await commands(), ['update_check', 'update_download', 'update_install'])
      } else {
        await wait('update_on_close')
        const expected = ['update_check', 'update_download', 'update_on_close']
        if (kind === 'interrupted') expected.unshift('update_check', 'update_download')
        assert.deepEqual(await commands(), expected)
        assert.equal(await p.locator('.cw-update-banner').count(), 0)
        const [check, download, queue] = await p.evaluate(() => window.upgrades.slice(-3))
        assert.equal(check.args.tests, false)
        assert.equal(download.args.expected, '0.1.1')
        assert.deepEqual(queue.args, { path: 'verified.zip', version: '0.1.1' })
        await p.click('#tab-updates')
        const now = p.locator('#cw-update-row [data-cw-update="install"]')
        assert.equal(await now.innerText(), 'Update now')
        assert.match(await p.innerText('#cw-update-row'), /install when you quit/)
        if (kind === 'custom') {
          assert.match(await p.innerText('#custom-layer-note'), /Installed v55 <b>local<\/b>\. Release layer v56/)
          assert.equal(await p.locator('#custom-layer-note b, [data-cw-update="layer-update"], #update-autoLayer').count(), 0)
          assert.ok(await p.isChecked('#update-autoInstall'))
        } else if (kind === 'quiet') {
          assert.ok(await p.isChecked('#update-autoLayer'))
          await now.click()
          await wait('update_install')
        } else {
          await p.click(kind === 'playing' ? '#update-offline' : '#update-autoInstall')
          await p.waitForFunction(() => window.upgrades.at(-1)?.args.path === null)
          assert.ok(!(await commands()).includes('update_install'))
        }
      }
      assert.deepEqual(errors, [])
    } catch (error) {
      throw new Error('Automatic updates (' + kind + '): ' + error.message, { cause: error })
    } finally {
      await p.close()
    }
  }
  for (const group of [['quiet', 'restart', 'playing', 'custom'], ['changing', 'corrupt', 'offline'], ['setup', 'pinned', 'optout'], ['probe', 'preparing', 'channel', 'interrupted'], ['late-game', 'late-prep', 'late-review']]) {
    await Promise.all(group.map(test))
  }
  console.log('Launcher update checks passed in 17 isolated sessions.')
}
