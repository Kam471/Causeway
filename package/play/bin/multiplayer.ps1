# Experimental multiplayer and co-op with a friend. Run by launch.ps1 at each start; returns at
# once, changing nothing, unless LARP_NATIVE_MODS is 1, LARP_COOP is set, or the game's Settings
# screen (Causeway tab, Multiplayer rows) asks for it. Returns the co-op server's process when it
# started one (launch.ps1 stops it when the game ends), else nothing.
#
# sixm (https://github.com/traidy2222/FasterMP, GPL-3.0-or-later) is downloaded from its own release
# page on the first start, checked against the SHA-256 below and unpacked with its licence files.
# Nothing of sixm is in Causeway's zip. Managed installs stay pinned until Causeway updates.
#
# LARP_COOP:
#   host            starts a sixm server on this PC for friends (downloaded the same way, into
#                   play\coop-server), copies its invite code to the clipboard and writes it to
#                   play\coop-invite.txt, and joins it once the game's world is up.
#   sixm-xxxx-...   a friend's invite code (or host:port): the game joins it once the world is up.
#                   Kept in play\coop-friend.txt for "rejoin".
#   rejoin          the last friend's code given here.
# The launcher's switches win; when it leaves them unset, the "multiplayer" (on, off) and "coop"
# (host, rejoin, off) lines of the game's settings.ini decide (its Settings screen writes them).
# Any failure is a warning: the game still starts, without multiplayer.
param([Parameter(Mandatory)][string]$Bin, [string]$Title, [switch]$EndJoin)

$release = 'p11.201'
$base = "https://github.com/traidy2222/FasterMP/releases/download/$release"
$modZip = @{ Name = 'sixm-mod-p11.zip'; Sha256 = '10090A539220CE4FE82D163E5B7599E10845274868EEC575F301D0141D3964C8' }
# The files in the mod zip, so every Causeway player runs the very same sixm (its own updater is
# off under Causeway, see step 2).
$modFiles = @{ 'sixm.dll' = 'EC58F13634D4F072FE789F2413D829B81D87B0135655AF720192D0D8AE5BA916'; 'sixm_host.dll' = '194ACF210977A05AF3EFFD09D0423F26C5BC519D2BF30C412010228547B4A32A' }
# LARP_SIXM_UI=1: sixm as it comes (its browser, console keys, updates); unset: sixm stays underneath.
$sixmUi = "$env:LARP_SIXM_UI".Trim() -eq '1'
$serverZip = @{ Name = 'sixm-server-p11.zip'; Sha256 = '67A0A4B7BA5209F4C04C21949E873A1B88C7D4B49C26F85F7773E02DBA611ED0' }
# The server exe inside that zip, checked the same way: a host folder from an older pin gets the
# pinned server (and its resources) instead of keeping the old one.
$serverExeSha256 = '1B8A38841EE7273429BF59123DEEBF8B4C05D6D2683574F5312BA383389681CC'

$play = Split-Path -Parent $Bin

# An invite is for one game. Keep a small journal in sixm's profile so even a game or
# launcher crash cannot leave the player's story and autojoin preferences changed forever.
$localAppData = if ($env:LOCALAPPDATA) { $env:LOCALAPPDATA } else { [Environment]::GetFolderPath('LocalApplicationData') }
$sixmData = if ($localAppData) { Join-Path $localAppData 'larp\mods-data\sixm' }
$journal = if ($sixmData) { Join-Path $sixmData 'causeway-join-v1.json' }
$joinFiles = 'last-server.txt', 'last-server-mode.txt', 'start-mode.txt', 'no-autojoin.txt'
function Get-ProfileFile([string]$name) {
    $path = Join-Path $sixmData $name
    if (-not (Test-Path -LiteralPath $path)) { return }
    $file = Get-Item -LiteralPath $path -Force -ErrorAction Stop
    if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $file.Length -gt 32768) {
        throw "Unexpected sixm profile file: $name"
    }
    $file
}
function Restore-SixmJoin {
    $ErrorActionPreference = 'Stop'
    if (-not $journal -or -not (Get-ProfileFile 'causeway-join-v1.json')) { return }
    $saved = ConvertFrom-Json -InputObject ([IO.File]::ReadAllText($journal))
    if ($saved.version -ne 1 -or -not $saved.target -or -not $saved.files) { throw 'Unknown sixm profile backup.' }
    $owned = $true
    if ($last = Get-ProfileFile 'last-server.txt') {
        $current = [IO.File]::ReadAllText($last.FullName).Trim()
        $owned = ($current -split '\s+')[0] -eq $saved.target
    }
    if ($reload = Get-ProfileFile 'rejoin.txt') {
        if (([IO.File]::ReadAllText($reload.FullName).Trim() -split '\s+')[0] -eq $saved.target) {
            Remove-Item -LiteralPath $reload.FullName
        }
    }
    # Restore the target last, so a retry can still recognize our session.
    foreach ($name in 'no-autojoin.txt', 'start-mode.txt', 'last-server-mode.txt', 'last-server.txt') {
        $current = Get-ProfileFile $name
        if ($name -eq 'no-autojoin.txt' -and $current) { continue }
        if ($name -like 'last-server*' -and -not $owned) { continue }
        if ($name -like '*mode.txt' -and $current -and [IO.File]::ReadAllText($current.FullName).Trim() -ne 'free') { continue }
        if (-not $saved.files.PSObject.Properties[$name]) { throw "Incomplete sixm profile backup: $name" }
        $prior = $saved.files.$name
        if ($null -ne $prior) {
            [IO.File]::WriteAllBytes((Join-Path $sixmData $name), [Convert]::FromBase64String($prior))
        } elseif ($current) {
            Remove-Item -LiteralPath $current.FullName
        }
    }
    Remove-Item -LiteralPath $journal
}
if ($EndJoin) {
    Restore-SixmJoin
    return
}

# The game's status line for the launcher (play\coop-status.txt), and the layer's notices.
# Defined here, before anything can fail, so every failure below can report a status too.
$statusFile = Join-Path $play 'coop-status.txt'
function Set-CoopStatus([string]$text) {
    try { Set-Content -LiteralPath $statusFile -Value $text -Encoding ASCII } catch { }
}

# Stale per-launch files: last run's invite/status/crash must not read as this run's.
Remove-Item -LiteralPath (Join-Path $play 'coop-invite.txt'), (Join-Path $play 'coop-ready.txt'), $statusFile, (Join-Path $play 'coop-crash.txt') -ErrorAction SilentlyContinue

# A line of the game's settings.ini (the newest under LARP_DATA_DIR), '' when there is none.
function Get-GameRow([string]$key) {
    if (-not $env:LARP_DATA_DIR -or -not (Test-Path -LiteralPath $env:LARP_DATA_DIR)) { return '' }
    $ini = Get-ChildItem -LiteralPath $env:LARP_DATA_DIR -Directory -ErrorAction SilentlyContinue |
        ForEach-Object { Get-Item -LiteralPath (Join-Path $_.FullName 'settings.ini') -ErrorAction SilentlyContinue } |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $ini) { return '' }
    foreach ($line in Get-Content -LiteralPath $ini.FullName -ErrorAction SilentlyContinue) {
        if ($line -match "^\s*$key\s*=\s*([^#;]*)") { return $Matches[1].Trim().Trim('"', "'").Trim().ToLowerInvariant() }
    }
    ''
}

# What is asked: the launcher's switches first, then the game's Settings screen.
$coop = "$env:LARP_COOP".Trim()
if (-not $coop) {
    $row = Get-GameRow 'coop'
    if ($row -eq 'host' -or $row -eq 'rejoin') { $coop = $row; Write-Host "co-op: $row (set in the game's Settings screen)" }
}
if ($coop -eq '0' -or $coop -eq 'off') { $coop = '' }
if ($coop -match '^sixm-') { $coop = $coop.ToLowerInvariant() }
$wanted = switch ("$env:LARP_NATIVE_MODS".Trim()) {
    '1' { $true }
    '' { (Get-GameRow 'multiplayer') -eq 'on' }
    default { $false }
}
if (-not $wanted -and -not $coop) { return }
$env:LARP_COOP_STATUS_FILE = $statusFile

$mods = if ($env:LARP_MODS) { $env:LARP_MODS } else { Join-Path $Bin 'mods' }
# Do not load a stale client after a rejected join. The other opt-in
# loader also reads this folder when LARP_MODS_ONLY is set.
$env:LARP_NATIVE_MODS = '0'
if ($coop -or (Test-Path -LiteralPath (Join-Path $mods 'sixm_host.dll'))) {
    Remove-Item -Path 'env:LARP_MODS_ONLY' -ErrorAction SilentlyContinue
}
if (-not $localAppData) {
    Write-Warning 'multiplayer: no local app data folder found; multiplayer off this start.'
    Set-CoopStatus 'multiplayer: no local app data folder found; multiplayer off this start.'
    return
}
$sixmData = Join-Path $localAppData 'larp\mods-data\sixm'
# The layer loads this folder; sixm's host looks for its client here too.
$env:LARP_MODS = $mods
# Enable native mods only after all requested setup succeeds.
Remove-Item -Path 'env:LARP_COOP_MODE', 'env:LARP_COOP_SERVER_LOG', 'env:LARP_COOP_INVITE', 'env:LARP_COOP_READY' -ErrorAction SilentlyContinue
if (-not $sixmUi) { Remove-Item -Path 'env:SIXM_CLIENT_DLL' -ErrorAction SilentlyContinue }
# sixm's host checks which game build it runs on by this file.
if ($Title -and -not $env:LARP_GAME_EXE) { $env:LARP_GAME_EXE = $Title }

# Downloads $zip from sixm's release, checks it and unpacks it into a fresh folder; returns that folder.
function Get-SixmZip($zip, $work) {
    # Windows PowerShell 5.1: TLS 1.2 for GitHub, and no progress bar (it slows the download a lot).
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $ProgressPreference = 'SilentlyContinue'
    $file = Join-Path $work $zip.Name
    Write-Host "multiplayer: downloading $($zip.Name) ($release, first start only)"
    Invoke-WebRequest -ErrorAction Stop -UseBasicParsing -TimeoutSec 180 -Uri "$base/$($zip.Name)" -OutFile $file
    $got = (Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash
    if ($got -ne $zip.Sha256) { throw "$($zip.Name) is not the expected file (SHA-256 $got)" }
    $out = Join-Path $work ([IO.Path]::GetFileNameWithoutExtension($zip.Name))
    Expand-Archive -LiteralPath $file -DestinationPath $out -ErrorAction Stop
    $out
}

# Stage a verified release on the destination volume. A locked file must not leave half
# of a new client or server installed. Keep rollback copies until the on-disk check passes.
function Install-SixmBundle {
    param(
        [Parameter(Mandatory)][string]$Source,
        [Parameter(Mandatory)][string]$Destination,
        [Parameter(Mandatory)][hashtable]$Pins,
        [string[]]$Keep = @()
    )
    $ErrorActionPreference = 'Stop'
    $separator = [IO.Path]::DirectorySeparatorChar
    $src = [IO.Path]::GetFullPath($Source).TrimEnd($separator) + $separator
    $dest = [IO.Path]::GetFullPath($Destination).TrimEnd($separator) + $separator
    foreach ($name in $Pins.Keys) {
        if ((Get-FileHash -LiteralPath (Join-Path $src $name) -Algorithm SHA256).Hash -ne $Pins[$name]) {
            throw "The downloaded $name does not match the expected release."
        }
    }
    $stage = Join-Path $dest ('.causeway-update-' + [Guid]::NewGuid().ToString('N'))
    $plan = [Collections.Generic.List[object]]::new()
    $done = 0
    $keepBackup = $false
    [IO.Directory]::CreateDirectory($stage) | Out-Null
    try {
        foreach ($item in (Get-ChildItem -LiteralPath $src -File -Recurse -Force | Sort-Object FullName)) {
            $rel = $item.FullName.Substring($src.Length)
            $target = [IO.Path]::GetFullPath((Join-Path $dest $rel))
            if (-not $target.StartsWith($dest, [StringComparison]::OrdinalIgnoreCase)) { throw 'Invalid add-on file path.' }
            if ($Keep -contains $rel -and (Test-Path -LiteralPath $target)) { continue }
            $parent = [IO.Path]::GetDirectoryName($target)
            $path = $target
            while ($path.Length -ge $dest.Length) {
                if ((Test-Path -LiteralPath $path) -and ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint)) {
                    throw "Cannot update a linked add-on file or folder ($rel)."
                }
                $path = [IO.Path]::GetDirectoryName($path)
            }
            [IO.Directory]::CreateDirectory($parent) | Out-Null
            $temp = Join-Path $stage "$($plan.Count).new"
            $plan.Add(@{ Next = $temp; Target = $target; Old = (Join-Path $stage "$($plan.Count).old"); Exists = [IO.File]::Exists($target) })
            [IO.File]::Copy($item.FullName, $temp)
        }
        foreach ($row in $plan) {
            if ($row.Exists) { [IO.File]::Replace($row.Next, $row.Target, $row.Old) }
            else { [IO.File]::Move($row.Next, $row.Target) }
            $done++
        }
        foreach ($name in $Pins.Keys) {
            if ((Get-FileHash -LiteralPath (Join-Path $dest $name) -Algorithm SHA256).Hash -ne $Pins[$name]) {
                throw "The installed $name does not match the expected release."
            }
        }
    } catch {
        $reason = $_.Exception.Message
        for ($i = $done - 1; $i -ge 0; $i--) {
            $row = $plan[$i]
            try {
                if ($row.Exists) { [IO.File]::Replace($row.Old, $row.Target, $row.Next) }
                else { [IO.File]::Delete($row.Target) }
            } catch { $keepBackup = $true }
        }
        if ($keepBackup) { throw "$reason Restore unfinished. Backup files remain in $stage" }
        throw $reason
    } finally {
        if (-not $keepBackup) {
            foreach ($row in $plan) {
                Remove-Item -LiteralPath $row.Next, $row.Old -Force -ErrorAction SilentlyContinue
            }
            try { [IO.Directory]::Delete($stage) } catch { Write-Warning 'Could not remove the empty update folder.' }
        }
    }
}

function New-WorkFolder {
    $w = Join-Path ([IO.Path]::GetTempPath()) ('causeway-sixm-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force $w | Out-Null
    $w
}

# A server's invite code from its certificate's SHA-256 (hex), as sixm writes it: the first 60
# bits in groups of 5, in sixm's alphabet.
function Get-InviteCode([string]$fingerprint) {
    $abc = '0123456789abcdefghjkmnpqrstvwxyz'
    $bits = -join ($fingerprint.Substring(0, 16).ToCharArray() | ForEach-Object { [Convert]::ToString([Convert]::ToInt32([string]$_, 16), 2).PadLeft(4, '0') })
    $c = -join (0..11 | ForEach-Object { $abc[[Convert]::ToInt32($bits.Substring(5 * $_, 5), 2)] })
    "sixm-$($c.Substring(0, 4))-$($c.Substring(4, 4))-$($c.Substring(8, 4))"
}

# Both builds as one short tag, added to the invite code so a friend's start can tell a different
# build before joining: the layer's larp.exe (its SHA-256) and the game's exe (its version and
# size; it is too big to hash at each start). Computed on this PC, never stored in Causeway.
function Get-BuildTag {
    $layerExe = @('larp.exe', 'larp-200-fix.exe') | ForEach-Object { Join-Path $Bin $_ } | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if (-not $layerExe) { throw "no layer exe in $Bin (looked for larp.exe, larp-200-fix.exe)" }
    $layer = (Get-FileHash -Algorithm SHA256 -LiteralPath $layerExe).Hash
    $game = if ($Title -and (Test-Path -LiteralPath $Title)) { $g = Get-Item -LiteralPath $Title; "$($g.VersionInfo.FileVersion)|$($g.Length)" } else { 'none' }
    $sha = [Security.Cryptography.SHA256]::Create()
    $hex = -join ($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes("causeway-coop|$layer|$game")) | ForEach-Object { $_.ToString('x2') })
    (Get-InviteCode $hex).Substring(5, 4)
}

# A reload hint (120 seconds) takes priority over an ordinary join. It belongs
# to a previous game. Request free roam for this session only, then let sixm
# wait for the player and world before joining, as it normally does.
function Set-SixmJoin([string]$to) {
    $ErrorActionPreference = 'Stop'
    [IO.Directory]::CreateDirectory($sixmData) | Out-Null
    if ($env:LARP_COOP_SESSION -eq '0') {
        # Compatibility with the earlier helper. Let sixm handle startup
        # mode and reload notes, and keep autojoin on after the game.
        [IO.File]::WriteAllText((Join-Path $play 'coop-joined.txt'), $to)
        [IO.File]::WriteAllText((Join-Path $sixmData 'last-server.txt'), $to)
        [IO.File]::Delete((Join-Path $sixmData 'no-autojoin.txt'))
        return
    }
    $previous = [ordered]@{}
    foreach ($name in $joinFiles) {
        $file = Get-ProfileFile $name
        if ($file -and $file.Length -gt 4096) { throw "Unexpected sixm setting: $name" }
        $previous[$name] = if ($file) { [Convert]::ToBase64String([IO.File]::ReadAllBytes($file.FullName)) }
    }
    $reload = Get-ProfileFile 'rejoin.txt'
    $json = ConvertTo-Json -InputObject @{ version = 1; target = $to; files = $previous } -Compress
    $temp = "$journal.$([Guid]::NewGuid().ToString('N')).tmp"
    try {
        [IO.File]::WriteAllText($temp, $json)
        [IO.File]::Move($temp, $journal)
    } finally { Remove-Item -LiteralPath $temp -ErrorAction SilentlyContinue }
    try {
        [IO.File]::WriteAllText((Join-Path $sixmData 'last-server.txt'), $to)
        [IO.File]::WriteAllText((Join-Path $sixmData 'last-server-mode.txt'), 'free')
        [IO.File]::WriteAllText((Join-Path $sixmData 'start-mode.txt'), 'free')
        [IO.File]::Delete((Join-Path $sixmData 'no-autojoin.txt'))
        if ($reload) { [IO.File]::Delete($reload.FullName) }
        Remove-Item -Path 'env:SIXM_LAUNCH_JOIN' -ErrorAction SilentlyContinue
    } catch {
        Restore-SixmJoin
        throw
    }
}

# Recover a session interrupted before launch.ps1 could run its finally block.
# Never let a refused invite or a failed setup fall back to a previous server.
try {
    Restore-SixmJoin
    # Only the previous helper used this file. Retire its own saved
    # destination once, leaving any different browser selection alone.
    $joined = Join-Path $play 'coop-joined.txt'
    if (Test-Path -LiteralPath $joined -PathType Leaf) {
        $last = Get-ProfileFile 'last-server.txt'
        if ($last -and [IO.File]::ReadAllText($last.FullName).Trim() -eq [IO.File]::ReadAllText($joined).Trim()) {
            Remove-Item -LiteralPath $last.FullName -ErrorAction Stop
        }
        Remove-Item -LiteralPath $joined -ErrorAction Stop
    }
} catch {
    Set-CoopStatus "co-op: could not restore the previous sixm profile. Multiplayer is off this start."
    Write-Warning "co-op: could not restore the previous sixm profile: $($_.Exception.Message)"
    return
}
$friend = Join-Path $play 'coop-friend.txt'
if ($coop -eq 'rejoin') {
    $coop = if (Test-Path -LiteralPath $friend -PathType Leaf) { ([string](Get-Content -LiteralPath $friend -Raw)).Trim() } else { '' }
    if (-not $coop -or $coop -eq 'host') {
        $why = "co-op: no friend's invite code to rejoin yet. Paste one in the launcher once."
        Write-Warning $why
        Set-CoopStatus $why
        return
    }
}
if ($coop -and $coop -ne 'host') {
    if ($coop -match '^sixm-') { $coop = $coop.ToLowerInvariant() }
    $given = $coop
    $direct = $coop -match '^(?:\[[0-9a-f:]+\]|[a-z0-9_.-]+):([0-9]{1,5})$' -and [int]$Matches[1] -ge 1 -and [int]$Matches[1] -le 65535
    if ($coop.Length -gt 200 -or (-not $direct -and $coop -notmatch '^sixm-[0-9a-tv-z]{4}-[0-9a-tv-z]{4}-[0-9a-tv-z]{4}(?:-[0-9a-hjkmnp-tv-z]{4})?$')) {
        $why = 'co-op: could not read this invite. Paste the full code or host and port again.'
        Write-Warning $why
        Set-CoopStatus $why
        return
    }
    if ($coop -match '^(sixm-[0-9a-z]{4}-[0-9a-z]{4}-[0-9a-z]{4})-([0-9a-z]{4})$') {
        $code = $Matches[1]; $theirs = $Matches[2]
        try { $ours = Get-BuildTag } catch { $ours = $null }
        if (-not $ours -or $theirs -ne $ours) {
            $why = if ($ours) { "co-op: your friend is on a different build (theirs $theirs, yours $ours)." } else { 'co-op: your build could not be checked.' }
            $why += ' Both of you need the same Causeway release and game version. Update first, then join.'
            Set-CoopStatus $why
            Write-Warning $why
            return
        }
        $coop = $code
    } elseif (-not $direct) {
        Write-Host 'co-op: an invite from sixm without a build tag. The builds are not checked.'
    }
}

# 1. sixm in the mods folder: the pinned files, unless the player asked for sixm as it comes.
$ready = (Test-Path -LiteralPath (Join-Path $mods 'sixm_host.dll')) -and (Test-Path -LiteralPath (Join-Path $mods 'sixm.dll'))
if ($ready -and -not $sixmUi) {
    foreach ($f in $modFiles.Keys) {
        try { $h = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $mods $f)).Hash } catch { $h = $null }
        if ($h -ne $modFiles[$f]) {
            Write-Host "multiplayer: $f is not the pinned one (sixm updated itself); putting back $release"
            $ready = $false
        }
    }
}
if (-not $ready) {
    $work = New-WorkFolder
    try {
        $unpacked = Get-SixmZip $modZip $work
        Install-SixmBundle -Source $unpacked -Destination $mods -Pins $modFiles
        $ready = $true
        Write-Host "multiplayer: sixm $release installed in $mods"
    } catch {
        Write-Warning "multiplayer: sixm not installed: $($_.Exception.Message). The game starts without it."
        Set-CoopStatus "multiplayer: sixm not installed: $($_.Exception.Message). The game starts without it."
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}
if (-not $ready) {
    # Downloads failed: undo the switches set above, or the layer would load stale/incomplete
    # sixm DLLs from the mods folder anyway (mods.rs loads on LARP_NATIVE_MODS=1 OR
    # LARP_MODS_ONLY=1). LARP_MODS_ONLY is cleared only when this folder is sixm's own, so a
    # single-player mods folder elsewhere is left alone.
    Remove-Item -Path 'env:LARP_NATIVE_MODS' -ErrorAction SilentlyContinue
    try {
        $modsFull = [IO.Path]::GetFullPath($mods).TrimEnd('\', '/'); $defaultFull = [IO.Path]::GetFullPath((Join-Path $Bin 'mods')).TrimEnd('\', '/')
        $sameFolder = $modsFull -ieq $defaultFull
    } catch { $sameFolder = $false }
    if ($sameFolder) {
        Remove-Item -Path 'env:LARP_MODS_ONLY' -ErrorAction SilentlyContinue
        Remove-Item -Path 'env:LARP_MODS' -ErrorAction SilentlyContinue
    }
    return
}

# 2. sixm underneath: Causeway's launcher and the game's Causeway tab do the inviting and joining,
# so nothing of sixm's opens by itself. Its browser does not open on start (no-browser.txt), it
# does not update itself (no-update.txt: everyone keeps the pinned build), its browser and console
# move to Insert and End with no pad button (F8 stays first person), and the player has a name, so
# sixm never stops to ask for one. Chat (T, LB + Right), players (RB + Down), ride along (H,
# RB + Right) and talk (N) stay. A bindings file the player made in sixm is kept.
# LARP_SIXM_UI=1 leaves all of sixm's own as it comes.
function Get-CausewayBindings([switch]$Legacy) {
    # Keep the original 18 actions byte-compatible for exact seed detection.
    # The browser is on Insert and the console on End, neither on the pad.
    $rows = @(
        @('menu', 0x2D, 0), @('console', 0x23, 0), @('ride', 0x48, 0xA00), @('spawn', 0x72, 0x500),
        @('chat', 0x54, 0x600), @('command_chat', 0xBF, 0), @('roster', 0xC0, 0x880), @('talk', 0x4E, 0),
        @('up', 0x26, 0x40), @('down', 0x28, 0x80), @('left', 0x25, 0x100), @('right', 0x27, 0x200),
        @('accept', 0x0D, 0x4), @('back', 0x1B, 0x8), @('secondary', 0x52, 0x10), @('tertiary', 0x4D, 0x20),
        @('page_up', 0x21, 0x400), @('page_down', 0x22, 0x800)
    ) | ForEach-Object { '{"id":"' + $_[0] + '","key":' + $_[1] + ',"pad":' + $_[2] + '}' }
    # The three additional voice actions start unbound, as in build 196.
    if (-not $Legacy) {
        foreach ($action in 'hotmic', 'radio', 'radio2') {
            $rows += '{"id":"' + $action + '","key":0,"pad":0}'
        }
    }
    '{"layout":3,"causeway":true,"rows":[' + ($rows -join ',') + ']}'
}
function Set-CausewayProfile {
    $ErrorActionPreference = 'Stop'
    [IO.Directory]::CreateDirectory($sixmData) | Out-Null
    foreach ($f in 'no-browser.txt', 'no-update.txt') {
        if (-not (Get-ProfileFile $f)) {
            Set-Content -LiteralPath (Join-Path $sixmData $f) -Value 'causeway' -Encoding ASCII
        }
    }
    # Retire only the exact two-line file the earlier helper seeded.
    $keys = Get-ProfileFile 'keys.txt'
    if ($keys -and [IO.File]::ReadAllText($keys.FullName).Trim() -eq "menu=Home
console=F8") { Remove-Item -LiteralPath $keys.FullName }
    if (-not (Get-ProfileFile 'bindings.json')) {
        Set-Content -LiteralPath (Join-Path $sixmData 'bindings.json') -Encoding ASCII -Value (Get-CausewayBindings)
    }
    # The name friends see: LARP_COOP_NAME, else the one sixm has, else Player-<4 digits>, once.
    $nameFile = Join-Path $sixmData 'name.txt'
    $name = "$env:LARP_COOP_NAME".Trim()
    if ($name -and $name -notmatch '^[A-Za-z0-9][A-Za-z0-9 _-]{1,14}[A-Za-z0-9]$') {
        Write-Warning "co-op: name '$name' not used: 3 to 16 letters, digits, spaces, _ or -, starting and ending with a letter or digit"
        $name = ''
    }
    $had = if (Get-ProfileFile 'name.txt') { [IO.File]::ReadAllText($nameFile).Trim() } else { '' }
    if (-not $name -and ($had -eq '' -or $had -eq 'player' -or $had -eq 'unnamed')) { $name = 'Player-' + (Get-Random -Minimum 1000 -Maximum 10000) }
    if ($name -and $name -ne $had) { Set-Content -LiteralPath $nameFile -Value $name -NoNewline -Encoding ASCII }
    # sixm's console is off F8 now: first person stays there.
    if (-not $env:LARP_FIRST_PERSON_KEY) { $env:LARP_FIRST_PERSON_KEY = 'F8' }
}
try {
    if ($sixmUi) {
        foreach ($f in 'no-browser.txt', 'no-update.txt', 'bindings.json') {
            $item = Get-ProfileFile $f
            $defaults = if ($f -eq 'bindings.json') { Get-CausewayBindings; Get-CausewayBindings -Legacy } else { 'causeway' }
            if ($item -and $defaults -ccontains [IO.File]::ReadAllText($item.FullName).Trim()) {
                Remove-Item -LiteralPath $item.FullName -ErrorAction Stop
            }
        }
        # Its browser and console off the layer's F9 and F10, as before Causeway ran it: Home and F8.
        if (-not (Test-Path -LiteralPath (Join-Path $sixmData 'bindings.json')) -and -not (Test-Path -LiteralPath (Join-Path $sixmData 'keys.txt'))) {
            New-Item -ItemType Directory -Force $sixmData | Out-Null
            Set-Content -LiteralPath (Join-Path $sixmData 'keys.txt') -Value "menu=Home
console=F8" -Encoding ASCII
        }
        Write-Host 'multiplayer: sixm as it comes (LARP_SIXM_UI=1): Home its server browser, F8 its console, first person F12'
    } else {
        Set-CausewayProfile
        Write-Host 'multiplayer: on, run by Causeway. invites in the launcher, rows on the game Settings screen (Causeway tab). T chat, N talk'
    }
} catch {
    Write-Warning "multiplayer: sixm settings not written: $($_.Exception.Message)"
    Set-CoopStatus 'multiplayer: could not write the sixm profile. Multiplayer is off this start.'
    return
}

# Set-CoopStatus and $statusFile are defined near the top of this script (after $play),
# so early failures above can report a status as well.

# Ready check, shown in the launch window, play\coop-ready.txt and the game's Settings screen
# (Causeway tab, through LARP_COOP_READY): read only, nothing is changed. The firewall is checked
# for hosting only, where a friend has to reach this PC.
function Get-ReadyCheck([string]$serverExe) {
    $ready = [ordered]@{}
    try { $ready['build'] = "$(Get-BuildTag) (must match your friend's)" } catch { $ready['build'] = 'unknown' }
    $ready['sixm'] = if ($sixmUi) { 'managed by sixm' } else { "installed ($release)" }
    $ready['DualSense'] = if (Test-Path -LiteralPath (Join-Path $Bin 'SDL3.dll')) { 'SDL3.dll found' } else { 'no SDL3.dll: sixm cannot read a DualSense' }
    if ($serverExe) {
        $allowed = $null
        try {
            $allowed = Get-NetFirewallApplicationFilter -Program $serverExe -ErrorAction Stop | Get-NetFirewallRule -ErrorAction Stop |
                Where-Object { $_.Enabled -eq 'True' -and $_.Direction -eq 'Inbound' -and $_.Action -eq 'Allow' }
        } catch { }
        $ready['firewall'] = if ($allowed) { 'sixm-server allowed' } else { 'not allowed yet: PC setup can add it' }
    }
    $lines = $ready.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }
    $env:LARP_COOP_READY = ($lines | ForEach-Object { $_ -replace ';', ',' }) -join ';'
    try { Set-Content -LiteralPath (Join-Path $play 'coop-ready.txt') -Value $lines -Encoding ASCII } catch { }
    foreach ($l in $lines) { Write-Host "co-op ready check: $($l -replace '=', ': ')" }
}

# 3. Host or join only after the client and its profile are ready.
if (-not $coop) { $env:LARP_NATIVE_MODS = '1'; return }
if ($coop -ne 'host') {
    try { Set-SixmJoin $coop } catch {
        Write-Warning "co-op: could not write the join target: $($_.Exception.Message). The game starts without co-op."
        Set-CoopStatus 'co-op: could not write the join target. Check the sixm profile and try again.'
        return
    }
    $env:LARP_COOP_MODE = 'join'
    $env:LARP_NATIVE_MODS = '1'
    Set-CoopStatus 'co-op: joining your friend once your game has loaded.'
    Get-ReadyCheck $null
    try { Set-Content -LiteralPath $friend -Value $given -NoNewline -Encoding ASCII -ErrorAction Stop } catch { Write-Warning 'co-op: the invite could not be saved for rejoin.' }
    Write-Host 'co-op: joining your friend once the world is up'
    return
}
$serverDir = Join-Path $play 'coop-server'
$exe = Join-Path $serverDir 'sixm-server.exe'
$server = $null
try {
    $havePinned = $false
    if (Test-Path -LiteralPath $exe) {
        try { $havePinned = (Get-FileHash -Algorithm SHA256 -LiteralPath $exe).Hash -eq $serverExeSha256 } catch { $havePinned = $false }
    }
    if (-not $havePinned) {
        if (Test-Path -LiteralPath $exe) { Write-Host "multiplayer: sixm-server is not the pinned one ($release); putting back $release" }
        $work = New-WorkFolder
        try {
            $unpacked = Get-SixmZip $serverZip $work
            Install-SixmBundle -Source (Join-Path $unpacked 'sixm-server-p11') -Destination $serverDir -Pins @{ 'sixm-server.exe' = $serverExeSha256 } -Keep 'server.toml', 'admins.txt'
        } finally {
            Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    $toml = Join-Path $serverDir 'server.toml'
    if (-not (Test-Path -LiteralPath $toml)) {
        Set-Content -LiteralPath $toml -Encoding ASCII -Value @(
            '# co-op with friends (Causeway): reached by invite code, not listed. See HOSTING.md.',
            'who = "friends"',
            'max_players = 4'
        )
    }
    $log = Join-Path $serverDir 'server.log'
    Remove-Item -LiteralPath $log, "$log.err" -ErrorAction SilentlyContinue
    # No window of its own: it shares the launch script's console (hidden when the launcher starts
    # the game), its output goes to server.log. A hidden window of its own can still show where
    # Windows Terminal is the default terminal. LARP_SIXM_UI=1 keeps the old start.
    $show = if ($sixmUi) { @{ WindowStyle = 'Hidden' } } else { @{ NoNewWindow = $true } }
    $server = Start-Process -FilePath $exe -WorkingDirectory $serverDir @show -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    # Its first line says where it listens and its certificate, which the invite code comes from.
    $line = $null
    foreach ($i in 1..60) {
        Start-Sleep -Milliseconds 500
        if ($server.HasExited) { break }
        $line = Get-Content -LiteralPath $log -ErrorAction SilentlyContinue | Where-Object { $_ -match 'certificate sha256 [0-9a-f]{16}' } | Select-Object -First 1
        if ($line) { break }
    }
    if (-not $line) {
        if (-not $server.HasExited) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue }
        throw "the server did not start (see $log)"
    }
    if ($line -notmatch '(?:^|\s)sixm-server on \S+:([0-9]{1,5}) \(UDP/QUIC\); certificate sha256 ([0-9a-f]{64})\s*$' -or
        [int]$Matches[1] -lt 1 -or [int]$Matches[1] -gt 65535) {
        throw 'unexpected server address or certificate'
    }
    $port = $Matches[1]
    $invite = Get-InviteCode $Matches[2]
    try { $invite = "$invite-$(Get-BuildTag)" } catch { Write-Warning "co-op: invite code without a build tag: $($_.Exception.Message)" }
    Set-SixmJoin "127.0.0.1:$port"
    Set-Content -LiteralPath (Join-Path $play 'coop-invite.txt') -Value $invite -Encoding ASCII -ErrorAction Stop
    # The game reads the server's log for its notices and the ready line, and shows the code.
    $env:LARP_COOP_SERVER_LOG = $log
    $env:LARP_COOP_INVITE = $invite
    $env:LARP_COOP_MODE = 'host'
    $env:LARP_NATIVE_MODS = '1'
    Set-CoopStatus "co-op: hosting, server up, your game is loading. Invite code: $invite"
    Get-ReadyCheck $exe
    try { Set-Clipboard -Value $invite } catch { }
    Write-Host ''
    Write-Host "co-op: hosting. send your friend this invite code (it is on your clipboard):"
    Write-Host "    $invite"
    Write-Host "co-op: it stays the same every time you host. If Windows asks about the network for sixm-server, allow it."
    Write-Host ''
    $server
} catch {
    if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue }
    $env:LARP_NATIVE_MODS = '0'
    try { Restore-SixmJoin } catch { Write-Warning 'co-op: profile recovery will retry on next start.' }
    Remove-Item -LiteralPath (Join-Path $play 'coop-invite.txt') -ErrorAction SilentlyContinue
    Remove-Item -Path 'env:LARP_COOP_MODE', 'env:LARP_COOP_SERVER_LOG', 'env:LARP_COOP_INVITE' -ErrorAction SilentlyContinue
    Write-Warning "co-op: not hosting: $($_.Exception.Message). The game starts without it."
    Set-CoopStatus "co-op: not hosting: $($_.Exception.Message)"
}
