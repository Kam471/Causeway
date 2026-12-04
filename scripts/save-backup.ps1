# save-backup.ps1: keeps a copy of the game's saves. Each <Data>\<title>\saves folder (Data defaults to
# %LOCALAPPDATA%\victory\data) is copied to <Into>\<time>-<Tag>\<title>\saves (Into defaults to
# %LOCALAPPDATA%\victory\save-backups), unless the newest copy already holds the same files (path, size and time).
# Only copies this script made (a files.txt inside) are ever removed: the oldest past -Keep (200; a copy is under 1 MB).
# play-wide.ps1 runs it when the game starts and when it closes (-NoSaveBackup there turns that off). Added on 2026-12-04
# after a test script of the rig deleted an hour of the owner's saves. To restore: close the game, then copy a backup's
# <title>\saves folder over %LOCALAPPDATA%\victory\data\<title>\saves.
param([string]$Data = "$env:LOCALAPPDATA\victory\data", [string]$Into = "$env:LOCALAPPDATA\victory\save-backups", [int]$Keep = 200, [string]$Tag = 'copy')
$ErrorActionPreference = 'Stop'
$titles = @(Get-ChildItem $Data -Directory -ErrorAction SilentlyContinue | Where-Object { Test-Path (Join-Path $_.FullName 'saves') })
if (-not $titles) { 'save backup: no saves found'; return }
$lines = foreach ($t in $titles) {
    $root = Join-Path $t.FullName 'saves'
    Get-ChildItem $root -Recurse -File | ForEach-Object { '{0}{1}|{2}|{3}' -f $t.Name, $_.FullName.Substring($root.Length), $_.Length, $_.LastWriteTimeUtc.Ticks }
}
$sign = (@($lines) | Sort-Object) -join "`n"
New-Item -ItemType Directory -Force $Into | Out-Null
function Get-Copies { @(Get-ChildItem $Into -Directory | Where-Object { Test-Path (Join-Path $_.FullName 'files.txt') } | Sort-Object Name) }
$copies = Get-Copies
if ($copies.Count -and [IO.File]::ReadAllText((Join-Path $copies[-1].FullName 'files.txt')) -eq $sign) { "save backup: unchanged since $($copies[-1].Name)"; return }
$dest = Join-Path $Into ('{0:yyyyMMdd-HHmmss-fff}-{1}' -f (Get-Date), $Tag)
for ($n = 2; Test-Path $dest; $n++) { $dest = Join-Path $Into ('{0:yyyyMMdd-HHmmss-fff}-{1}-{2}' -f (Get-Date), $Tag, $n) }
foreach ($t in $titles) {
    $to = Join-Path $dest $t.Name; New-Item -ItemType Directory -Force $to | Out-Null
    Copy-Item (Join-Path $t.FullName 'saves') $to -Recurse -Force
}
[IO.File]::WriteAllText((Join-Path $dest 'files.txt'), $sign)
$copies = Get-Copies
if ($copies.Count -gt $Keep) { $copies[0..($copies.Count - $Keep - 1)] | ForEach-Object { Remove-Item $_.FullName -Recurse -Force } }
"save backup: $dest"
