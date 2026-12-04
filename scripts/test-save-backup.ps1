# test-save-backup.ps1: checks save-backup.ps1 on made-up folders in the temp folder (never the game's saves).
# Prints PASS or FAIL per case and ALL PASS at the end; exit code 1 when a case fails.
$ErrorActionPreference = 'Stop'
$t = Join-Path ([IO.Path]::GetTempPath()) ("save-backup-test-" + [guid]::NewGuid()); $data = "$t\data"; $into = "$t\backups"; $bad = 0
$sb = Join-Path $PSScriptRoot 'save-backup.ps1'
function Check([string]$name, [bool]$ok) { if ($ok) { "PASS $name" } else { "FAIL $name"; $script:bad = 1 } }
function Copies { @(Get-ChildItem $into -Directory | Where-Object { Test-Path "$($_.FullName)\files.txt" } | Sort-Object Name) }
try {
    $r = & $sb -Data $data -Into $into
    Check 'no saves: nothing copied' ($r -like '*no saves found*' -and -not (Test-Path $into))
    New-Item -ItemType Directory -Force "$data\T1\saves\u\Player\v1" | Out-Null; Set-Content "$data\T1\saves\u\Player\v1\0" 'one' -NoNewline
    New-Item -ItemType Directory -Force "$data\T2" | Out-Null
    & $sb -Data $data -Into $into -Tag start | Out-Null
    $c = Copies
    Check 'first copy made' ($c.Count -eq 1 -and (Get-Content "$($c[0].FullName)\T1\saves\u\Player\v1\0" -Raw) -eq 'one')
    Check 'a title without saves is left out' (-not (Test-Path "$($c[0].FullName)\T2"))
    $r = & $sb -Data $data -Into $into -Tag end
    Check 'unchanged saves: no second copy' ($r -like '*unchanged*' -and (Copies).Count -eq 1)
    New-Item -ItemType Directory -Force "$data\T1\saves\u\SARC0000\v13" | Out-Null; Set-Content "$data\T1\saves\u\SARC0000\v13\0" 'hour' -NoNewline
    & $sb -Data $data -Into $into -Tag end | Out-Null
    $c = Copies
    Check 'new save: second copy holds it' ($c.Count -eq 2 -and (Get-Content "$($c[-1].FullName)\T1\saves\u\SARC0000\v13\0" -Raw) -eq 'hour')
    Check 'the first copy is untouched' (-not (Test-Path "$($c[0].FullName)\T1\saves\u\SARC0000"))
    New-Item -ItemType Directory -Force "$into\mine" | Out-Null; Set-Content "$into\mine\keep.txt" 'x'
    Set-Content "$data\T1\saves\u\Player\v1\0" 'two' -NoNewline
    & $sb -Data $data -Into $into -Keep 2 | Out-Null
    $c = Copies
    Check 'past -Keep the oldest copy goes' ($c.Count -eq 2 -and (Get-Content "$($c[-1].FullName)\T1\saves\u\Player\v1\0" -Raw) -eq 'two' -and (Get-Content "$($c[0].FullName)\T1\saves\u\SARC0000\v13\0" -Raw) -eq 'hour')
    Check 'a folder it did not make is never removed' (Test-Path "$into\mine\keep.txt")
    Check 'the saves themselves are untouched' ((Get-Content "$data\T1\saves\u\Player\v1\0" -Raw) -eq 'two' -and (Test-Path "$data\T1\saves\u\SARC0000\v13\0"))
} finally { Remove-Item $t -Recurse -Force -ErrorAction SilentlyContinue }
if ($bad) { 'SOME FAILED'; exit 1 } else { 'ALL PASS' }
