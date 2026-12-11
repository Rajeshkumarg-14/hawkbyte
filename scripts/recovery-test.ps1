#Requires -Version 7
<#
.SYNOPSIS
  Starts the built app with a damaged history database and checks that it recovers: the app keeps
  running, the damaged file is kept aside byte for byte, and a fresh valid database is created.
  Works in an isolated temporary data folder and stops only the process it started.
#>
[CmdletBinding()]
param([string]$Exe = (Join-Path (Split-Path -Parent $PSScriptRoot) 'target\release\hawkbyte.exe'))

$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $Exe)) { throw "Build first (missing $Exe)" }

$sandbox = Join-Path ([IO.Path]::GetTempPath()) ("hawkbyte-recovery-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
$dataDir = Join-Path $sandbox 'Hawkbyte'
New-Item -ItemType Directory -Path $dataDir | Out-Null
$db = Join-Path $dataDir 'hawkbyte.db'
$garbage = [byte[]](1..8192 | ForEach-Object { 0xAB })
[IO.File]::WriteAllBytes($db, $garbage)

$old = $env:LOCALAPPDATA
$env:LOCALAPPDATA = $sandbox
$proc = $null
$failures = @()
try {
    $proc = Start-Process -FilePath $Exe -ArgumentList '--startup' -PassThru
    Start-Sleep -Seconds 6
    if ($proc.HasExited) { $failures += "the app exited (code $($proc.ExitCode)) instead of recovering" }

    $aside = @(Get-ChildItem -LiteralPath $dataDir -Filter 'hawkbyte.db.damaged-*' -File | Where-Object { $_.Name -notmatch '-(wal|shm)$' })
    if ($aside.Count -ne 1) { $failures += "expected one preserved damaged file, found $($aside.Count)" }
    elseif ((Get-FileHash $aside[0].FullName -Algorithm SHA256).Hash -ne ([BitConverter]::ToString([Security.Cryptography.SHA256]::HashData($garbage)) -replace '-', '')) {
        $failures += 'the preserved file is not identical to the damaged original'
    }
    else { Write-Host "damaged file kept as $($aside[0].Name), identical to the original" }

    if (-not (Test-Path -LiteralPath $db)) { $failures += 'no new database was created' }
    else {
        # The app has the database open, so read it with shared access.
        $fs = [IO.File]::Open($db, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite)
        try { $buf = New-Object byte[] 15; [void]$fs.Read($buf, 0, 15) } finally { $fs.Dispose() }
        $head = [Text.Encoding]::ASCII.GetString($buf)
        if ($head -ne 'SQLite format 3') { $failures += "the new database has a bad header ('$head')" }
        else { Write-Host 'a fresh, valid database was created' }
    }
    if (-not $proc.HasExited) { Write-Host 'the app is running normally after recovery' }
}
finally {
    if ($proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 2
    $env:LOCALAPPDATA = $old
    Remove-Item -LiteralPath $sandbox -Recurse -Force -ErrorAction SilentlyContinue
}
if ($failures.Count) { $failures | ForEach-Object { Write-Host "FAIL: $_" -ForegroundColor Red }; exit 1 }
Write-Host 'RECOVERY TEST PASSED' -ForegroundColor Green
