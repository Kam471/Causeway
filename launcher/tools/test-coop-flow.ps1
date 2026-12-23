# Exercise the actual launch helper with no live profile, sockets, clipboard or executables.
# Optionally supply a directory with both upstream ZIPs to run the same cases with the real pins.
[CmdletBinding()]
param([string]$BundleDirectory)
$ErrorActionPreference = 'Stop'
$helper = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..\package\play\bin\multiplayer.ps1')).ProviderPath
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd([IO.Path]::DirectorySeparatorChar)
$fixture = Join-Path $temp ('causeway-flow-' + [Guid]::NewGuid().ToString('N'))
$play = Join-Path $fixture 'play [A]'
$bin = Join-Path $play 'bin'
$local = Join-Path $fixture 'profile'
$data = Join-Path $local 'larp\mods-data\sixm'
$client = Join-Path $bin 'mods'
$serverFolder = Join-Path $play 'coop-server'
$title = Join-Path $fixture 'test-title'
$layer = Join-Path $bin 'larp-200-fix.exe'
$vars = @('LARP_COOP', 'LARP_COOP_SESSION', 'LARP_NATIVE_MODS', 'LARP_MODS', 'LARP_MODS_ONLY', 'LARP_SIXM_UI', 'LARP_COOP_NAME',
    'LARP_COOP_MODE', 'LARP_COOP_SERVER_LOG', 'LARP_COOP_INVITE', 'LARP_COOP_READY', 'LARP_GAME_EXE',
    'LARP_FIRST_PERSON_KEY', 'LARP_COOP_STATUS_FILE', 'SIXM_LAUNCH_JOIN', 'SIXM_CLIENT_DLL')
$before = @{}
foreach ($v in $vars + @('LOCALAPPDATA', 'LARP_DATA_DIR')) { $before[$v] = [Environment]::GetEnvironmentVariable($v) }

function Assert-Case($condition, [string]$label) { if (-not $condition) { throw "Failed: $label" } }
function Put([string]$root, [string]$name, [string]$value) { [IO.File]::WriteAllText((Join-Path $root $name), $value) }
function Read-Plain([string]$root, [string]$name) { [IO.File]::ReadAllText((Join-Path $root $name)).Trim() }
function Reset-Launch([string]$choice = '') {
    foreach ($v in $vars) { [Environment]::SetEnvironmentVariable($v, $null) }
    $env:LARP_COOP = $choice
    $fake.clipboard = $null
    $fake.stopped = $false
    $fake.badLine = $false
}
function Invoke-WebRequest {
    [CmdletBinding()] param([string]$Uri, [string]$OutFile, [int]$TimeoutSec, [switch]$UseBasicParsing)
    $fake.downloads++
    $name = [IO.Path]::GetFileName($Uri)
    Assert-Case ($name -in @('sixm-mod-p11.zip', 'sixm-server-p11.zip')) 'known download'
    if ($fake.broken) { [IO.File]::WriteAllText($OutFile, 'wrong archive'); return }
    [IO.File]::Copy((Join-Path $BundleDirectory $name), $OutFile)
}
function Start-Process {
    param($FilePath, $WorkingDirectory, $RedirectStandardOutput, $RedirectStandardError, $WindowStyle, [switch]$NoNewWindow, [switch]$PassThru)
    Assert-Case ($FilePath -eq (Join-Path $serverFolder 'sixm-server.exe') -and $WorkingDirectory -eq $serverFolder) 'server path'
    $fake.starts++
    $prefix = if ($fake.badLine) { 'unknown message' } else { 'sixm-server on 0.0.0.0:30120 (UDP/QUIC);' }
    [IO.File]::WriteAllText($RedirectStandardOutput, "$prefix certificate sha256 " + ('0123456789abcdef' * 4))
    [pscustomobject]@{ Id = -1; HasExited = $false }
}
function Stop-Process {
    [CmdletBinding()] param([int]$Id, [switch]$Force)
    Assert-Case ($Id -eq -1) 'mock server only'
    $fake.stopped = $true
}
function Set-Clipboard { param([string]$Value) $fake.clipboard = $Value }
function Start-Sleep { param($Milliseconds) }
function Get-NetFirewallApplicationFilter { [CmdletBinding()] param($Program) throw 'unavailable in test' }
function Get-NetFirewallRule { [CmdletBinding()] param() throw 'unavailable in test' }
function Start-TestGame { & $helper -Bin $bin -Title $title }
function Close-TestGame { & $helper -Bin $bin -EndJoin }
function Assert-Solo([string]$label) {
    Assert-Case ($env:LARP_NATIVE_MODS -ne '1' -and $env:LARP_MODS_ONLY -ne '1' -and -not $env:LARP_COOP_MODE) $label
}
$fake = @{}
$fake.broken = $false
$fake.starts = 0
$fake.downloads = 0
try {
    $env:LOCALAPPDATA = $local
    $env:LARP_DATA_DIR = Join-Path $fixture 'settings'
    foreach ($dir in $bin, $data, (Join-Path $env:LARP_DATA_DIR 'slot')) { [IO.Directory]::CreateDirectory($dir) | Out-Null }
    [IO.File]::WriteAllText($title, 'dummy')
    [IO.File]::WriteAllText($layer, 'first build')
    Put $bin 'SDL3.dll' 'dummy'
    if (-not $BundleDirectory) {
        # Compile the script against test data by replacing only its five known hashes in a private copy.
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $BundleDirectory = $fixture
        $modDir = Join-Path $fixture 'mock-mod'
        $serverDir = Join-Path $fixture 'mock-server'
        $content = Join-Path $serverDir 'sixm-server-p11'
        foreach ($dir in $modDir, $content) { [IO.Directory]::CreateDirectory($dir) | Out-Null }
        Put $modDir 'sixm_host.dll' 'host'
        Put $modDir 'sixm.dll' 'client'
        Put $content 'sixm-server.exe' 'server'
        $modZip = Join-Path $fixture 'sixm-mod-p11.zip'
        $serverZip = Join-Path $fixture 'sixm-server-p11.zip'
        [IO.Compression.ZipFile]::CreateFromDirectory($modDir, $modZip)
        [IO.Compression.ZipFile]::CreateFromDirectory($serverDir, $serverZip)
        $text = [IO.File]::ReadAllText($helper)
        $pins = [regex]::Matches($text, "'[A-F0-9]{64}'")
        $files = @($modZip, (Join-Path $modDir 'sixm.dll'), (Join-Path $modDir 'sixm_host.dll'), $serverZip, (Join-Path $content 'sixm-server.exe'))
        Assert-Case ($pins.Count -eq $files.Count) 'all pins accounted for'
        for ($i = 0; $i -lt $files.Count; $i++) {
            $hash = (Get-FileHash -LiteralPath $files[$i] -Algorithm SHA256).Hash
            $text = $text.Replace($pins[$i].Value, "'$hash'")
        }
        $helper = Join-Path $fixture 'multiplayer.ps1'
        [IO.File]::WriteAllText($helper, $text)
    }
    Reset-Launch
    Start-TestGame
    Assert-Solo 'off by default'
    Assert-Case ($fake.downloads -eq 0 -and $fake.starts -eq 0) 'off stays offline'
    Reset-Launch 'rejoin'
    Start-TestGame
    Assert-Solo 'no previous friend must not fall back to multiplayer'
    Put $play 'coop-friend.txt' 'host'
    Reset-Launch 'rejoin'
    Start-TestGame
    Assert-Solo 'a corrupt friend file cannot start a server'
    Assert-Case ($fake.starts -eq 0) 'no server spawned on rejoin'
    foreach ($bad in 'sixm-abcd-1234-xxxx-bad', 'sixm-u000-0000-0000', 'localhost:0', 'localhost:65536', 'two words') {
        Reset-Launch $bad
        Start-TestGame
        Assert-Solo 'invalid join is blocked'
    }

    Put $data 'last-server.txt' 'previous:1234'
    Put $data 'last-server-mode.txt' 'story'
    Put $data 'start-mode.txt' 'story'
    Put $data 'no-autojoin.txt' 'manual'
    Put $data 'rejoin.txt' 'previous:1234'
    Put $data 'no-update.txt' 'manual'
    Put $data 'bindings.json' '{"causeway":true,"rows":[]}'
    Reset-Launch 'host'
    $proc = Start-TestGame
    Assert-Case ($proc.Id -eq -1 -and $env:LARP_COOP_MODE -eq 'host') 'returned only the server process'
    $invite = Read-Plain $play 'coop-invite.txt'
    Assert-Case ($invite -match '^sixm-04hm-asw9-nf6y-[0-9a-z]{4}$' -and $invite -eq $fake.clipboard) 'certificate and build tag'
    Assert-Case ((Read-Plain $serverFolder 'server.toml') -match 'who = "friends"') 'unlisted by default'
    Assert-Case ((Read-Plain $data 'last-server.txt') -eq '127.0.0.1:30120') 'local target'
    Assert-Case ((Read-Plain $data 'last-server-mode.txt') -eq 'free' -and (Read-Plain $data 'start-mode.txt') -eq 'free') 'one online session'
    Assert-Case (-not (Test-Path -LiteralPath (Join-Path $data 'no-autojoin.txt'))) 'one-time autojoin'
    Assert-Case (-not (Test-Path -LiteralPath (Join-Path $data 'rejoin.txt'))) 'old reload does not win'
    Assert-Case ((Read-Plain $data 'bindings.json') -eq '{"causeway":true,"rows":[]}') 'custom bindings retained'
    Assert-Case ((Read-Plain $data 'no-update.txt') -eq 'manual') 'manual marker retained'
    Assert-Case ($env:LARP_COOP_READY -match 'SDL3.dll found') 'literal paths in ready check'
    Put $data 'rejoin.txt' '127.0.0.1:30120'
    Close-TestGame
    Assert-Case (-not (Test-Path -LiteralPath (Join-Path $data 'rejoin.txt'))) 'clear own reload only'
    Assert-Case ((Read-Plain $data 'last-server.txt') -eq 'previous:1234' -and (Read-Plain $data 'last-server-mode.txt') -eq 'story') 'previous browser choice'
    Assert-Case ((Read-Plain $data 'start-mode.txt') -eq 'story' -and (Read-Plain $data 'no-autojoin.txt') -eq 'manual') 'restore preferences'
    Assert-Case ($fake.downloads -eq 2) 'one client and one server download'

    Reset-Launch ($invite.ToUpperInvariant())
    $env:SIXM_LAUNCH_JOIN = '1'
    Start-TestGame
    Assert-Case ($env:LARP_COOP_MODE -eq 'join' -and -not $env:SIXM_LAUNCH_JOIN) 'fresh selection wins'
    Assert-Case ((Read-Plain $data 'last-server.txt') -eq 'sixm-04hm-asw9-nf6y') 'strip build tag for sixm'
    Assert-Case ((Read-Plain $play 'coop-friend.txt') -eq $invite) 'keep full code with build tag'
    Assert-Case (-not (Test-Path -LiteralPath (Join-Path $play 'coop-invite.txt'))) 'stale invite cleared'
    # No cleanup, as on a launcher crash. The next start has to recover the old profile.
    Reset-Launch 'rejoin'
    [IO.File]::WriteAllText($layer, 'different build')
    Start-TestGame
    Assert-Solo 'wrong build'
    Assert-Case ((Read-Plain $play 'coop-status.txt') -match 'different build') 'diagnose build mismatch'
    Assert-Case ((Read-Plain $data 'last-server.txt') -eq 'previous:1234') 'recovered after crash'
    [IO.File]::WriteAllText($layer, 'first build')
    Reset-Launch 'rejoin'
    Start-TestGame
    Assert-Case ($env:LARP_COOP_MODE -eq 'join') 'same-build rejoin'
    Put $data 'last-server.txt' 'new:1234'
    Put $data 'rejoin.txt' 'new:1234'
    Close-TestGame
    Assert-Case ((Read-Plain $data 'last-server.txt') -eq 'new:1234' -and (Read-Plain $data 'rejoin.txt') -eq 'new:1234') 'preserve a different server chosen during play'
    Assert-Case ((Read-Plain $data 'last-server-mode.txt') -eq 'free') 'mode follows new choice'
    Reset-Launch '[2001:db8::1]:30120'
    Start-TestGame
    Assert-Case ($env:LARP_COOP_MODE -eq 'join') 'direct address'
    Close-TestGame
    Assert-Case ($fake.downloads -eq 2) 'no repeated downloads'
    Put $serverFolder 'server.toml' 'max_players = 2'
    Reset-Launch 'host'
    $fake.badLine = $true
    Start-TestGame
    Assert-Solo 'invalid server line'
    Assert-Case ($fake.stopped -and -not $fake.clipboard -and (Read-Plain $serverFolder 'server.toml') -eq 'max_players = 2') 'bad host cleaned up'
    Assert-Case ((Read-Plain $data 'last-server.txt') -eq 'new:1234') 'retain prior join on failure'
    Reset-Launch
    $env:LARP_NATIVE_MODS = '1'
    $env:LARP_SIXM_UI = '1'
    Start-TestGame
    Assert-Case ((Read-Plain $data 'bindings.json') -eq '{"causeway":true,"rows":[]}' -and (Read-Plain $data 'no-update.txt') -eq 'manual') 'switching to raw sixm preserves user settings'
    # A fresh managed profile has all 21 actions. Raw mode removes only our
    # exact seed, including the old layout without the optional voice rows.
    $bindings = Join-Path $data 'bindings.json'
    Remove-Item -LiteralPath $bindings
    Reset-Launch
    $env:LARP_NATIVE_MODS = '1'
    Start-TestGame
    $seed = Read-Plain $data 'bindings.json'
    $layout = $seed | ConvertFrom-Json
    Assert-Case ($layout.layout -eq 3 -and $layout.rows.Count -eq 21 -and @($layout.rows.id | Sort-Object -Unique).Count -eq 21) 'current sixm bindings'
    Assert-Case ($layout.rows[0].key -eq 45 -and $layout.rows[1].key -eq 35) 'Insert and End leave layer hotkeys free'
    foreach ($id in 'hotmic', 'radio', 'radio2') {
        $voice = $layout.rows | Where-Object { $_.id -ceq $id }
        Assert-Case ($null -ne $voice -and $voice.key -eq 0 -and $voice.pad -eq 0) 'voice shortcuts unbound'
    }
    $oldSeed = $seed.Substring(0, $seed.IndexOf(',{"id":"hotmic"')) + ']}'
    foreach ($original in $seed, $oldSeed) {
        Put $data 'bindings.json' $original
        Reset-Launch
        $env:LARP_NATIVE_MODS = '1'
        $env:LARP_SIXM_UI = '1'
        Start-TestGame
        Assert-Case (-not (Test-Path -LiteralPath $bindings)) 'retire exactly the default Causeway bindings in raw mode'
    }
    Reset-Launch 'example.com:30120'
    $env:LARP_COOP_SESSION = '0'
    Start-TestGame
    Close-TestGame
    Assert-Case ((Read-Plain $data 'last-server.txt') -eq 'example.com:30120') 'compatibility switch'
    Reset-Launch
    $env:LARP_NATIVE_MODS = '1'
    Start-TestGame
    Assert-Case (-not (Test-Path -LiteralPath (Join-Path $data 'last-server.txt'))) 'legacy join retired'
    Reset-Launch 'host'
    $fake.broken = $true
    Put $client 'sixm.dll' 'wrong'
    $env:LARP_MODS_ONLY = '1'
    Start-TestGame
    Assert-Solo 'bad client pin'
    Assert-Case ((Read-Plain $client 'sixm.dll') -eq 'wrong' -and (Read-Plain $play 'coop-status.txt') -match 'not the expected file') 'bad download refused'
    Write-Output 'Co-op flow passed with no live network, clipboard or processes.'
} finally {
    foreach ($v in $before.Keys) { [Environment]::SetEnvironmentVariable($v, $before[$v]) }
    $path = [IO.Path]::GetFullPath($fixture)
    if ([IO.Path]::GetDirectoryName($path) -eq $temp -and [IO.Path]::GetFileName($path) -match '^causeway-flow-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $path -Recurse -Force
    }
}
