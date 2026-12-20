import test from 'node:test'
import assert from 'node:assert/strict'
import { FileCount } from '../src/file-count.ts'

function harness() {
  let visible = true
  const queue: ((n: number) => void)[] = []
  const paints: (number | undefined)[] = []
  const source: FileCount<number> = new FileCount<number>(
    () => new Promise<number>(resolve => queue.push(resolve)),
    () => visible,
    () => paints.push(source.value),
  )
  return { source, queue, paints, visible: (v: boolean) => { visible = v } }
}

test('reopening a page shares its last count and coalesces overlapping requests', async () => {
  const { source, queue } = harness()
  const first = source.read()
  await Promise.resolve()
  assert.equal(source.read(), first)
  assert.equal(queue.length, 1)
  queue.shift()!(0)
  await first
  assert.equal(source.value, 0)
  await source.read()
  assert.equal(queue.length, 0)
  assert.equal(source.busy, false)
})

test('a game or preparation invalidates the count and drops any stale reply', async () => {
  const { source, queue, paints, visible } = harness()
  const old = source.read()
  await Promise.resolve()
  visible(false)
  source.invalidate()
  await source.read()
  queue.shift()!(99)
  await old
  assert.deepEqual(paints, [undefined, undefined])
  visible(true)
  const updated = source.read()
  await Promise.resolve()
  queue.shift()!(71)
  await updated
  assert.equal(source.value, 71)
})

test('several manual refreshes during a count queue at most one new walk', async () => {
  const { source, queue, paints } = harness()
  const old = source.read()
  await Promise.resolve()
  source.invalidate()
  const next = source.read()
  assert.equal(next, old)
  assert.equal(source.read(true), next)
  assert.equal(queue.length, 1)
  queue.shift()!(8)
  await Promise.resolve()
  assert.equal(queue.length, 1)
  queue.shift()!(9)
  await next
  assert.equal(source.value, 9)
  assert(!paints.includes(8))
})

test('a request cancelled before the first task does no work and errors stay retryable', async () => {
  const { source, visible, queue } = harness()
  const old = source.read()
  visible(false)
  source.invalidate()
  await old
  assert.equal(queue.length, 0)
  let attempt = 0
  const retry = new FileCount(async () => {
    if (++attempt === 1) throw new Error('transient')
    return 7
  }, () => true, () => {})
  await retry.read()
  assert.match(retry.hint, /Try again/)
  await retry.read()
  assert.equal(retry.value, 7)
})
