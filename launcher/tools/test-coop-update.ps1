# Test only the updater function from multiplayer.ps1. No game, network, or live profile.
$ErrorActionPreference = 'Stop'
$script = (Resolve-Path (Join-Path $PSScriptRoot '..\..\package\play\bin\multiplayer.ps1')).Path
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($script, [ref]$null, [ref]$errors)
if ($errors.Count) { throw $errors[0].Message }
$fn = $ast.Find({ param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Install-SixmBundle' }, $false)
if (-not $fn) { throw 'Missing Install-SixmBundle' }
. ([scriptblock]::Create($fn.Extent.Text))

$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd([IO.Path]::DirectorySeparatorChar)
$case = Join-Path $temp ('causeway-test-' + [Guid]::NewGuid().ToString('N'))
$src = Join-Path $case 'release [test]'
$dest = Join-Path $case 'installed [test]'
function Assert-FileText([string]$File, [string]$Text) {
    if ([IO.File]::ReadAllText((Join-Path $dest $File)) -cne $Text) { throw "Unexpected contents of $File" }
}
function Assert-NoStage {
    if (Get-ChildItem -LiteralPath $dest -Force -Filter '.causeway-update-*') { throw 'Left a staging folder behind' }
}
try {
    [IO.Directory]::CreateDirectory((Join-Path $src 'resources')) | Out-Null
    [IO.Directory]::CreateDirectory($dest) | Out-Null
    foreach ($file in 'server.toml', 'admins.txt', 'a.dll', 'z.exe') {
        [IO.File]::WriteAllText((Join-Path $src $file), 'new')
        [IO.File]::WriteAllText((Join-Path $dest $file), 'old')
    }
    [IO.File]::WriteAllText((Join-Path $src 'resources\example.txt'), 'new')
    $pin = (Get-FileHash -LiteralPath (Join-Path $src 'z.exe') -Algorithm SHA256).Hash
    $argsForTest = @{ Source = $src; Destination = $dest; Pins = @{ 'z.exe' = $pin; 'a.dll' = $pin }; Keep = @('server.toml', 'admins.txt') }
    if ([IO.Path]::DirectorySeparatorChar -eq '\') {
        $lock = [IO.File]::Open((Join-Path $dest 'z.exe'), 'Open', 'Read', 'None')
    } else {
        # Unix permits replacing an open file. Fail the last move after both
        # replacements and the new resource have already been applied.
        [IO.File]::WriteAllText((Join-Path $src 'zz-blocked'), 'new')
        [IO.Directory]::CreateDirectory((Join-Path $dest 'zz-blocked')) | Out-Null
    }
    try {
        $failed = $false
        try { Install-SixmBundle @argsForTest } catch { $failed = $true }
        if (-not $failed) { throw 'An incomplete update was reported as ready' }
    } finally {
        if ($lock) { $lock.Dispose() }
        else {
            [IO.File]::Delete((Join-Path $src 'zz-blocked'))
            [IO.Directory]::Delete((Join-Path $dest 'zz-blocked'))
        }
    }
    Assert-FileText 'a.dll' 'old'
    Assert-FileText 'z.exe' 'old'
    Assert-FileText 'admins.txt' 'old'
    if (Test-Path -LiteralPath (Join-Path $dest 'resources\example.txt')) { throw 'New resource left behind after rollback' }
    Assert-NoStage

    $argsForTest.Pins['a.dll'] = 'invalid'
    $failed = $false
    try { Install-SixmBundle @argsForTest } catch { $failed = $_.Exception.Message -like '*expected release*' }
    if (-not $failed) { throw 'An invalid pin did not stop the installation' }
    Assert-FileText 'a.dll' 'old'
    $argsForTest.Pins['a.dll'] = $pin
    Install-SixmBundle @argsForTest
    Install-SixmBundle @argsForTest
    Assert-FileText 'a.dll' 'new'
    Assert-FileText 'z.exe' 'new'
    Assert-FileText 'resources\example.txt' 'new'
    Assert-FileText 'server.toml' 'old'
    Assert-FileText 'admins.txt' 'old'
    Assert-NoStage
    Write-Output 'Co-op update, retry, rollback, wrong pin and personal settings passed.'
} finally {
    if ([IO.Path]::GetDirectoryName($case) -eq $temp -and [IO.Path]::GetFileName($case) -match '^causeway-test-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $case -Recurse -Force
    }
}
