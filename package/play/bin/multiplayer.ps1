# Experimental multiplayer: puts sixm in the mods folder. Run by launch.ps1 when
# LARP_NATIVE_MODS is 1; nothing else calls it.
#
# sixm (https://github.com/traidy2222/sixm, GPL-3.0-or-later) is downloaded from its own
# release page on the first start, checked against the SHA-256 below and unpacked with its
# licence files. Nothing of sixm is in Causeway's zip. sixm updates itself after that.
# Any failure is a warning: the game still starts, without multiplayer.
param([Parameter(Mandatory)][string]$Bin)

$mods = if ($env:LARP_MODS) { $env:LARP_MODS } else { Join-Path $Bin 'mods' }
# The layer loads this folder; sixm's host looks for its client here too.
$env:LARP_MODS = $mods

$release = 'p11.190'
$url = "https://github.com/traidy2222/sixm/releases/download/$release/sixm-mod-p11.zip"
$sha256 = '32420A86825FA9151E0CCBC7000CE3E06A297B479EC9D6F971F8855B5740DAFF'

if ((Test-Path (Join-Path $mods 'sixm_host.dll')) -and (Test-Path (Join-Path $mods 'sixm.dll'))) {
    Write-Host "multiplayer: sixm in $mods"
    return
}
$work = Join-Path ([IO.Path]::GetTempPath()) ("causeway-sixm-" + [Guid]::NewGuid().ToString('N'))
try {
    New-Item -ItemType Directory -Force $mods, $work | Out-Null
    $zip = Join-Path $work 'sixm.zip'
    # Windows PowerShell 5.1: TLS 1.2 for GitHub, and no progress bar (it slows the download a lot).
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $ProgressPreference = 'SilentlyContinue'
    Write-Host "multiplayer: downloading sixm $release (9 MB, first start only)"
    Invoke-WebRequest -UseBasicParsing -TimeoutSec 120 -Uri $url -OutFile $zip
    $got = (Get-FileHash -Algorithm SHA256 $zip).Hash
    if ($got -ne $sha256) { throw "the download is not the expected file (SHA-256 $got)" }
    $unpacked = Join-Path $work 'unpacked'
    Expand-Archive -LiteralPath $zip -DestinationPath $unpacked
    Get-ChildItem -LiteralPath $unpacked -File | Copy-Item -Destination $mods -Force
    Write-Host "multiplayer: sixm $release installed in $mods. F8 in the game opens the server browser"
} catch {
    Write-Warning "multiplayer: sixm not installed: $($_.Exception.Message). The game starts without it."
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
