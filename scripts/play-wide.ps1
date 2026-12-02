# Play-Wide: the 32:9 test build (wide\victory.exe) at 5120x1440 with DLSS Performance and frame generation off. The
# saved DLSS and frame generation settings and the launcher's remembered victory.exe are put back when the game closes,
# so Play-MyRig.cmd stays the normal game. Frame generation at 5120x1440 filled the card's memory after 14 minutes
# (2026-12-02: 14 to 16 fps from then on); -FrameGen 2 turns it on again. ASCII only.
param([string]$Size = '5120x1440', [ValidateSet('quality', 'balanced', 'performance')][string]$Dlss = 'performance', [ValidateSet(0, 2)][int]$FrameGen = 0, [string]$Extra = '', [ValidateSet('auto', 'yes', 'no')][string]$Preload = 'no')
$g = Split-Path $PSScriptRoot -Parent; $h = "$env:LOCALAPPDATA\victory"; $utf8 = New-Object System.Text.UTF8Encoding($false)
$set = "$h\victory-settings.txt"; $json = "$h\rig-launcher.json"
if (Get-Process victory -ErrorAction SilentlyContinue) { 'The game is already running. Close it first.'; return }
function Get-Saved([string]$name) { if ([IO.File]::ReadAllText($set) -match "(?m)^VICTORY_MENU_$name=([a-z0-9]+)") { $Matches[1] } else { '' } }
function Set-Saved([string]$name, [string]$from, [string]$to) {
    # Only while it still holds what this script (or the start) left there: a change made in the F1 menu is kept.
    $t = [IO.File]::ReadAllText($set)
    if ($from -and $t -match "(?m)^VICTORY_MENU_$name=$from\r?$") { [IO.File]::WriteAllText($set, ($t -replace "(?m)^VICTORY_MENU_$name=[a-z0-9]+", "VICTORY_MENU_$name=$to"), $utf8) }
}
$dlssWas = Get-Saved 'DLSS'; $fgWas = Get-Saved 'FRAMEGEN'; $jsonWas = [IO.File]::ReadAllText($json)
try {
    Set-Saved 'DLSS' $dlssWas $Dlss; Set-Saved 'FRAMEGEN' $fgWas "$FrameGen"
    $sets = "VICTORY_NATIVE_SIZE=$Size,VICTORY_PRESSURE_RELATIVE=1,VICTORY_POOL_TIGHTEST=1,VICTORY_SCREEN_EARLY=1"; [string[]]$quiet = @(); if ($Extra) { $sets += ",$Extra"; $quiet += '-Yes' }
    & powershell -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\play-rig.ps1" -Exe "$g\game_scarlett_master.exe" -Victory "$g\wide\victory.exe" -Res 1440 -Dlss $Dlss -FrameGen 2 -Preload $Preload @quiet -Set $sets
} finally {
    if ($dlssWas) { Set-Saved 'DLSS' $Dlss $dlssWas }
    if ($fgWas) { Set-Saved 'FRAMEGEN' "$FrameGen" $fgWas }
    [IO.File]::WriteAllText($json, $jsonWas, $utf8)
}
