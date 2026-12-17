// Verify the production dialog in disposable profiles. Never use the
// real webview storage, so previewing it cannot consume anyone's welcome.
import assert from 'node:assert/strict'

export async function verifyWelcome(browser, url, mock) {
  for (const mode of ['existing', 'new', 'motion', 'skip', 'stored', 'interrupted']) {
    const reduced = mode === 'existing' || mode === 'new'
    const p = await browser.newPage({
      viewport: mode === 'new' ? { width: 840, height: 610 } : { width: 1100, height: 720 },
      reducedMotion: reduced ? 'reduce' : 'no-preference',
    })
    const errors = []
    p.setDefaultTimeout(6500)
    p.on('pageerror', e => errors.push(e.message))
    try {
      await p.route('**/*', r => r.request().url().startsWith(url) ? r.continue() : r.abort())
      await p.addInitScript(mock)
      await p.addInitScript(m => {
        if (m !== 'new') localStorage.setItem('causeway.onboarded', '1')
        if (m === 'stored') localStorage.setItem('causeway.reduceMotion', '1')
        localStorage.setItem('causeway.seen', JSON.stringify({ version: '0.1.0', build: 'ab-1230', names: [] }))
      }, mode)
      await p.goto(url)
      const dialog = p.locator('#tour-drawer')
      const step = id => p.waitForSelector('#tour-drawer[data-scene="' + id + '"]')
      const flag = () => p.evaluate(() => localStorage.getItem('causeway.welcome.v2'))
      const click = action => p.locator('[data-tour="' + action + '"]').click()
      await step('welcome')
      assert.equal(await flag(), null)
      assert.equal(await dialog.getAttribute('aria-modal'), 'true')
      assert.equal(await dialog.locator('.welcome-dot').count(), mode === 'new' ? 8 : 4)
      assert.equal(await p.locator('#app-frame > .shell').evaluate(n => n.inert), true)
      assert.equal(await p.locator('[data-tour="pause"]').isVisible(), !reduced && mode !== 'stored')
      if (mode === 'skip') {
        await click('skip')
      } else if (mode === 'interrupted') {
        await click('next')
        await step('play')
        await p.reload()
        await step('welcome')
        assert.equal(await flag(), null)
        const pause = p.locator('[data-tour="pause"]')
        const bar = p.locator('.welcome-dot[aria-current="step"] i')
        await p.emulateMedia({ reducedMotion: 'reduce' })
        await pause.waitFor({ state: 'hidden' })
        assert.equal(await bar.evaluate(e => e.getAnimations().length), 0)
        await p.emulateMedia({ reducedMotion: 'no-preference' })
        await pause.waitFor({ state: 'visible' })
        assert.equal(await pause.innerText(), 'Resume')
        await pause.click()
        await bar.evaluate(e => e.getAnimations()[0].finish())
        await step('play')
        await click('skip')
      } else if (mode === 'motion') {
        // Change the animation's time, never wait through nine real seconds.
        const bar = p.locator('.welcome-dot[aria-current="step"] i')
        await click('pause')
        assert.equal(await bar.evaluate(e => e.getAnimations()[0].playState), 'paused')
        await click('pause')
        await p.bringToFront()
        for (const dest of ['play', 'monitor', 'updates']) {
          await bar.evaluate(e => e.getAnimations()[0].finish())
          await step(dest)
        }
        assert.equal(await bar.evaluate(e => e.getAnimations().length), 0)
        assert.equal(await flag(), null)
        await click('done')
      } else {
        await p.keyboard.press('Tab')
        assert.equal(await dialog.evaluate(n => n.contains(document.activeElement)), true)
        await p.keyboard.press('ArrowRight')
        await step('play')
        await p.keyboard.press('ArrowLeft')
        await step('welcome')
        await p.locator('[data-tour="dot"][data-step="2"]').click()
        await step('monitor')
        assert.equal(await p.evaluate(() => document.activeElement.dataset.step), '2')
        await click('next')
        await step('updates')
        if (mode === 'new') {
          for (const dest of ['pc', 'auto', 'addons', 'ready']) {
            await click('next')
            await step(dest)
            assert.equal(await p.locator('.welcome-live').evaluate(e => e.scrollWidth <= e.clientWidth + 1), true, dest)
          }
          assert.ok(await p.locator('[data-tour="play"]').isVisible())
        }
        if (mode === 'existing') await p.keyboard.press('Escape')
        else await click('done')
      }
      assert.equal(await flag(), '1')
      assert.equal(await dialog.isHidden(), true)
      assert.equal(await p.locator('#app-frame > .shell').evaluate(n => n.inert), false)
      await p.reload()
      await p.waitForSelector('#tab-play')
      assert.equal(await dialog.isHidden(), true)
      if (mode === 'existing') {
        await p.click('#tab-settings')
        await p.click('[data-action="tour-again"]')
        await step('welcome')
        await click('skip')
        await p.click('[data-action="tour-setup"]')
        await step('pc')
        await click('skip')
      }
      assert.deepEqual(errors, [])
    } catch (error) {
      throw new Error('V2 welcome (' + mode + '): ' + error.message, { cause: error })
    } finally {
      await p.close()
    }
  }
  console.log('Welcome, setup, animation, replay, stored and system motion preferences passed.')
}
