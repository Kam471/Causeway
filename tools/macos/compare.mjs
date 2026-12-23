// Compare two reviewed summaries without reading logs or invoking the app.
// Every displayed label is fixed. Values use the same whitelist at capture
// and comparison time, including when reading another machine's report.
import { closeSync, constants, fstatSync, openSync, readSync, realpathSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

import { comparison } from './comparison.mjs'
export { filterFacts } from './comparison.mjs'

export function compare(a, b) {
  const { notes, rows, footer } = comparison(a, b)
  return [
    '# Causeway Mac comparison', '',
    ...notes.flatMap(note => [note, '']),
    '| Check | Mac A | Mac B |', '| --- | --- | --- |',
    ...rows.map(({ label, left, right }) => '| ' + [label, left, right].join(' | ') + ' |'),
    ...(footer.length ? ['', ...footer] : []),
  ].join('\n')
}

export function readSummary(path) {
  const fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK)
  try {
    const file = fstatSync(fd)
    if (!file.isFile() || !file.size || file.size > 128 * 1024) throw new Error('Expected a small summary file.')
    const buffer = Buffer.alloc(file.size + 1)
    const count = readSync(fd, buffer, 0, buffer.length, 0)
    if (count !== file.size) throw new Error('Summary changed during the read.')
    return JSON.parse(buffer.toString('utf8', 0, count))
  } finally {
    closeSync(fd)
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2)
  if (args.length !== 2) {
    console.log('Usage: node compare.mjs A/summary.json B/summary.json')
    process.exitCode = args.length === 1 && args[0] === '--help' ? 0 : 2
  } else {
    try {
      console.log(compare(...args.map(readSummary)))
    } catch {
      console.error('Could not compare both summaries. Choose two regular summary.json files under 128 KiB.')
      process.exitCode = 1
    }
  }
}
