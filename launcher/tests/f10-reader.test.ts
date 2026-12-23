import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmdirSync, unlinkSync, utimesSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import assert from 'node:assert/strict'

const script = readFileSync(new URL('../../package/play/bin/launch.ps1', import.meta.url), 'utf8')
const start = '# causeway: f10-begin'
const end = '# causeway: f10-end'
const reader = script.split(start)[1]?.split(end)[0] ?? ''

test('F10 reader stays separate from Play and co-op', () => {
  assert.equal(script.split(start).length, 2)
  assert.equal(script.split(end).length, 2)
  assert.match(reader, /LARP_LAUNCHER_WINS/)
  assert.match(reader, /LARP_F10_ORDER/)
  assert.doesNotMatch(reader, /Start-Process|multiplayer\.ps1|Set-Content|New-Item|Remove-Item(?! "env:\$v")/i)
})

test('Windows PowerShell uses the final nonempty choice and the same settings file as the editor', {
  skip: process.platform !== 'win32',
}, () => {
  const root = mkdtempSync(join(tmpdir(), 'causeway-f10-'))
  const folders: string[] = []
  const files = new Map<string, string>()
  const fixture = (name: string, text: string, year: number) => {
    const dir = name ? join(root, name) : root
    if (name) { mkdirSync(dir); folders.push(dir) }
    const path = join(dir, 'settings.ini')
    const contents = '\ufeff' + text
    writeFileSync(path, contents)
    files.set(path, contents)
    const date = new Date(Date.UTC(year, 5, 10))
    utimesSync(path, date, date)
  }
  try {
    fixture('b', 'frame_rate=40', 2021)
    fixture('a [1]', [
      'Frame_Rate = 40',
      'FRAME_RATE = "  default  " ; keep the cap',
      "REFLEX = 'default'",
      'reflex = "boost"',
      'reflex = ; blank',
      'Frame_Generator = streamline',
      'frame_generator = default # later',
    ].join('\r\n'), 2021)
    fixture('old', 'frame_rate=60', 2020)
    // An unrelated, newer scratch file belongs to no title.
    fixture('', 'frame_rate=60', 2022)
    const shell = join(process.env.SystemRoot!, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe')
    const cmd = `
$ErrorActionPreference = 'Stop'
function Read-Overrides([string]$order,[string]$wins) {
  $env:LARP_F10_ORDER = $order
  $env:LARP_LAUNCHER_WINS = $wins
  $env:LARP_FRAME_RATE = '30'
  $env:LARP_REFLEX = 'on'
  $env:LARP_FRAME_GENERATOR = 'dlss'
  ${reader}
  Write-Output "choices=$env:LARP_FRAME_RATE/$env:LARP_REFLEX/$env:LARP_FRAME_GENERATOR"
}
Read-Overrides '' '0'
Read-Overrides '1' '1'
Read-Overrides 'off' '0'
`
    const out = execFileSync(shell, ['-NoProfile','-NonInteractive','-Command',cmd], {
      encoding:'utf8', timeout:20000, windowsHide:true,
      env:{ ...process.env, LARP_DATA_DIR:root },
    })
    assert.deepEqual(out.split(/\r?\n/).filter(s => s.startsWith('choices=')), [
      'choices=30//dlss',
      'choices=30/on/dlss',
      'choices=/on/dlss',
    ])
    for (const [path, value] of files) assert.equal(readFileSync(path,'utf8'), value)
  } finally {
    for (const path of files.keys()) unlinkSync(path)
    for (const path of folders) rmdirSync(path)
    rmdirSync(root)
  }
})

test('F10 overrides win on a fresh launch and every mapped Default restores the launcher', {
  skip: process.platform !== 'win32',
}, () => {
  const choices: Record<string,string> = {
    resolution:'3840x2400', frame_rate:'30', upscaler:'off', upscaler_mode:'native',
    upscaler_sharpening:'off', frame_generation:'off', frame_generator:'dlss', fullscreen:'off',
    display_mode:'windowed', mfg_unlocker:'off', keyboard_prompts:'off', ds_haptics:'off', ds_bt_buffer:'64', haptics_gain:'8',
    ds_trigger_rumble:'vibration', pad_rumble:'off', vehicle_camera:'on', ray_tracing:'off',
    graphics:'ultra', reflex:'off', texture_detail:'full', first_person:'off',
    first_person_fov:'game', ultrawide_hud:'off', exit_game:'off', pad_hides_cursor:'off',
    panel_key:'off',
  }
  const mappings = Array.from(reader.matchAll(/\b([a-z0-9_]+)='(LARP_[A-Z0-9_]+)'/g), ([, key, name]) => [key, name])
  assert.deepEqual(mappings.map(([key]) => key).sort(), Object.keys(choices).sort())
  const root = mkdtempSync(join(tmpdir(), 'causeway-f10-loop-'))
  const folder = join(root, 'local')
  const file = join(folder, 'settings.ini')
  const shell = join(process.env.SystemRoot!, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe')
  const env = { ...process.env, LARP_DATA_DIR:root, LARP_F10_ORDER:'1', LARP_LAUNCHER_WINS:'0' }
  const values = Object.fromEntries(mappings.map(([, name]) => [name, 'from-launcher']))
  const cmd = `
$ErrorActionPreference = 'Stop'
${reader}
$left = @('${mappings.map(([, name]) => name).join("','")}') | Where-Object { [Environment]::GetEnvironmentVariable($_) -eq 'from-launcher' }
Write-Output "remaining=$(@($left).Count)"
`
  const check = (text: string, expected: number) => {
    writeFileSync(file, text)
    const output = execFileSync(shell, ['-NoProfile','-NonInteractive','-Command',cmd], {
      encoding:'utf8', timeout:20000, windowsHide:true, env:{ ...env, ...values },
    })
    assert.equal(output.trim().split(/\r?\n/).at(-1), 'remaining=' + expected)
    assert.equal(readFileSync(file,'utf8'),text)
  }
  try {
    mkdirSync(folder)
    const overrides = Object.entries(choices).map(([key,v]) => `${key} = "${v}"`).join('\r\n')
    const defaults = Object.keys(choices).map(key => `${key.toUpperCase()}=Default ; use launcher`).join('\n')
    check('\ufeff' + defaults + '\r\n' + overrides, 0)
    check(overrides + '\r\n' + defaults, mappings.length)
  } finally {
    if (existsSync(file)) unlinkSync(file)
    if (existsSync(folder)) rmdirSync(folder)
    rmdirSync(root)
  }
})
