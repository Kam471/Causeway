# Play-Wide: the game at 5120x1440 (32:9) with DLSS Performance, the frame generation saved in F1 and the settings measured here
# (docs/rig-launcher.md, the nights of 2026-12-02 and 12-03). The saved DLSS and frame generation settings and the
# launcher's remembered victory.exe are put back when the game closes, so Play-MyRig.cmd stays the normal game. -FrameGen 0
# turns frame generation off; -Extra adds switches and wins over the ones here. -Safe (Play-Wide-Safe.cmd) is the build
# and the switches of the last clean long drive, without what is newer. ASCII only.
param([string]$Size = '5120x1440', [ValidateSet('quality', 'balanced', 'performance')][string]$Dlss = 'performance', [ValidateSet(-1, 0, 2, 3, 4)][int]$FrameGen = -1, [string]$Extra = '', [ValidateSet('auto', 'yes', 'no')][string]$Preload = 'no', [switch]$Safe)
$g = Split-Path $PSScriptRoot -Parent; $h = "$env:LOCALAPPDATA\victory"; $utf8 = New-Object System.Text.UTF8Encoding($false)
$set = "$h\victory-settings.txt"; $json = "$h\rig-launcher.json"
if (Get-Process victory -ErrorAction SilentlyContinue) { 'The game is already running. Close it first.'; return }
function Get-Saved([string]$name) { if ([IO.File]::ReadAllText($set) -match "(?m)^VICTORY_MENU_$name=([a-z0-9]+)") { $Matches[1] } else { '' } }
function Set-Saved([string]$name, [string]$from, [string]$to) {
    # Only while it still holds what this script (or the start) left there: a change made in the F1 menu is kept.
    $t = [IO.File]::ReadAllText($set)
    if ($from -and $t -match "(?m)^VICTORY_MENU_$name=$from\r?$") { [IO.File]::WriteAllText($set, ($t -replace "(?m)^VICTORY_MENU_$name=[a-z0-9]+", "VICTORY_MENU_$name=$to"), $utf8) }
}
# Says which other programs hold the graphics card's memory: past the limit Windows leaves, every frame waits for moves
# (2026-12-03: 2.3 GB in one program, 8 frames a second). Only a message; nothing is closed.
function Show-CardMemory {
    try {
        $own = 'dwm', 'csrss', 'explorer', 'victory', 'system'; $sum = @{}
        foreach ($x in (Get-Counter '\GPU Process Memory(*)\Dedicated Usage' -ErrorAction Stop).CounterSamples) {
            if ($x.CookedValue -lt 30MB -or $x.InstanceName -notmatch 'pid_(\d+)') { continue }
            $n = (Get-Process -Id ([int]$Matches[1]) -ErrorAction SilentlyContinue).ProcessName
            if ($n -and $own -notcontains $n) { $sum[$n] = [double]$sum[$n] + $x.CookedValue }
        }
        foreach ($e in $sum.GetEnumerator() | Where-Object Value -ge 300MB | Sort-Object Value -Descending) {
            Write-Host ("{0} holds {1:N1} GB of the graphics card's memory. Close it before playing, or the game can lag badly." -f $e.Key, ($e.Value / 1GB)) -ForegroundColor Yellow
        }
    } catch { }
}
Show-CardMemory
$dlssWas = Get-Saved 'DLSS'; $fgWas = Get-Saved 'FRAMEGEN'; if ($FrameGen -lt 0 -and $fgWas) { $FrameGen = [int]$fgWas } elseif ($FrameGen -lt 0) { $FrameGen = 2 } $jsonWas = [IO.File]::ReadAllText($json)
try {
    Set-Saved 'DLSS' $dlssWas $Dlss; Set-Saved 'FRAMEGEN' $fgWas "$FrameGen"
    $sets = "VICTORY_NATIVE_SIZE=$Size,VICTORY_PRESSURE_RELATIVE=1,VICTORY_POOL_TIGHTEST=1,VICTORY_SCREEN_EARLY=1"
    # More of the card for geometry, and the mirror's changed words as one dispatch.
    $sets += ",VICTORY_TEXTURE_ROOM_PERCENT=92,VICTORY_CARD_WINDOWS_PERCENT=97,VICTORY_CARD_WINDOWS_MB=5120,VICTORY_POOL_WORDS=1"
    # The submitting thread's work split over two threads; no freezes when the camera turns (windows kept 30 s); the present
    # called by the sending thread; copies of aliased textures taken straight.
    $sets += ",VICTORY_ARENA_AHEAD=1,VICTORY_SUBMIT_SPLIT=1,VICTORY_OFF_LINE=1,VICTORY_COMING_AT_SUBMIT=0,VICTORY_WINDOW_STICKY_S=30,VICTORY_PRESENT_SENT=1,VICTORY_ALIAS_DIRECT=1"
    # The streamed 3D data once on the card, only its changed parts sent, the pages the title keeps writing left open, and
    # the preludes recorded by the sending thread.
    $sets += ",VICTORY_ARENA_MIRROR=1,VICTORY_ARENA_MIRROR_MAX_MB=64,VICTORY_ARENA_MIRROR_MB=3584,VICTORY_ARENA_DUE_DIFF=1,VICTORY_ARENA_HOT=1,VICTORY_PRELUDES_SENT=1"
    $exe = "$g\victory.exe"
    if ($Safe) { $exe = "$g\safe\victory.exe" } else {
        # Newest, not driven yet: the next group looked at beside the current one, the mirror's sweep and the present's copy
        # off the submitting thread.
        $sets += ",VICTORY_ASK_NEXT=1,VICTORY_SWEEP_BESIDE=1,VICTORY_PRESENT_COPY_SENT=1,VICTORY_ARENA_MIRROR_MB=2560,VICTORY_CARD_WINDOWS_MB=4096"
    }
    [string[]]$quiet = @(); if ($Extra) { $sets += ",$Extra"; $quiet += '-Yes' }
    & powershell -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\play-rig.ps1" -Exe "$g\game_scarlett_master.exe" -Victory $exe -Res 1440 -Dlss $Dlss -FrameGen 2 -Preload $Preload @quiet -Set $sets
} finally {
    if ($dlssWas) { Set-Saved 'DLSS' $Dlss $dlssWas }
    if ($fgWas) { Set-Saved 'FRAMEGEN' "$FrameGen" $fgWas }
    [IO.File]::WriteAllText($json, $jsonWas, $utf8)
}
