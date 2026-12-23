// The kit can run outside a checkout. These checks detect an incomplete
// copy or mixed build, not publisher identity. Only use a trusted kit.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { lstatSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const files = [
  'Causeway.app/Contents/MacOS/causeway',
  'Causeway.app/Contents/Helpers/causeway-rosetta',
  'Guest/play/bin/larp.exe',
  'Tools/larp', 'Tools/xtask', 'Tools/rosetta', 'Tools/verify.mjs', 'Tools/kit.mjs', 'Tools/compare.mjs', 'Tools/comparison.mjs',
]
const filename = 'Kit.json'
const formats = new Set(['debug', 'release'])

function regular(root, name, maxSize) {
  const parts = name.split('/')
  let path = root
  for (const [i, part] of parts.entries()) {
    path = join(path, part)
    const entry = lstatSync(path)
    if (i < parts.length - 1 ? !entry.isDirectory()
        : !entry.isFile() || !entry.size || entry.size > maxSize) {
      throw new Error(`Unexpected file or link at ${name}`)
    }
  }
  return readFileSync(path)
}

function checksums(root) {
  return Object.fromEntries(files.map(name => {
    const data = regular(root, name, 512 * 1024 * 1024)
    return [name, createHash('sha256').update(data).digest('hex')]
  }))
}

function validate(revision, modified, guest) {
  if (typeof revision !== 'string' || !/^[a-f0-9]{40}$/.test(revision)
    || typeof modified !== 'boolean' || !formats.has(guest)) {
    throw new Error('Invalid kit revision or build profile.')
  }
}

export function writeKit(root, revision, modified, guest) {
  validate(revision, modified, guest)
  const data = { version: 5, revision, modified, guest, checksums: checksums(root) }
  writeFileSync(join(root, filename), JSON.stringify(data, null, 2) + '\n', { flag: 'wx' })
}

export function checkKit(root) {
  const data = JSON.parse(regular(root, filename, 8192).toString('utf8'))
  if (data?.version !== 5) throw new Error('Unsupported kit version.')
  const { revision, modified, guest } = data
  validate(revision, modified, guest)
  // Only fixed filenames are opened, irrespective of manifest contents.
  for (const [name, digest] of Object.entries(checksums(root))) {
    if (data.checksums?.[name] !== digest) throw new Error(`Kit file differs from this build: ${name}`)
  }
  return { revision, modified, guest }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [action, root, profile] = process.argv.slice(2)
  if (action === 'create' && root && formats.has(profile)) {
    const git = (...args) => execFileSync('/usr/bin/git', args, { encoding: 'utf8' }).trim()
    writeKit(resolve(root), git('rev-parse', '--verify', 'HEAD'), !!git('status', '--porcelain'), profile)
  } else if (action === 'check' && root && !profile) {
    const { revision, modified, guest } = checkKit(resolve(root))
    console.log(`Kit files match ${revision}${modified ? ' (local edits)' : ''}, ${guest} guest.`)
  } else {
    throw new Error('Usage: node kit.mjs check KIT_DIRECTORY')
  }
}
