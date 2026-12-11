#Requires -Version 7
<#
.SYNOPSIS
  Smoke test of the built app: starts it tray-only (as at sign-in), measures idle resource use,
  checks it keeps running and creates its database, then stops only the process it started.
.PARAMETER Seconds
  How long to observe idle use (default 30).
.PARAMETER WithWindow
  Also open the window (normal launch) and measure the extra cost.
#>
[CmdletBinding()]
param(
    [int]$Seconds = 30,
    [switch]$WithWindow,
    [string]$Exe = (Join-Path (Split-Path -Parent $PSScriptRoot) 'target\release\hawkbyte.exe')
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $Exe)) { throw "Build first: cargo build --release  (missing $Exe)" }

function Get-Tree([int]$RootId) {
    # the app plus any WebView2 children it started
    $all = Get-CimInstance Win32_Process
    $ids = [System.Collections.Generic.HashSet[int]]::new()
    [void]$ids.Add($RootId)
    do {
        $added = $false
        foreach ($p in $all) {
            if ($ids.Contains([int]$p.ParentProcessId) -and $ids.Add([int]$p.ProcessId)) { $added = $true }
        }
    } while ($added)
    Get-Process -Id ([int[]]$ids) -ErrorAction SilentlyContinue
}

function Measure-Tree([int]$RootId) {
    $procs = Get-Tree $RootId
    [pscustomobject]@{
        Processes = @($procs).Count
        WorkingSetMB = [math]::Round((($procs | Measure-Object WorkingSet64 -Sum).Sum) / 1MB, 1)
        PrivateMB = [math]::Round((($procs | Measure-Object PrivateMemorySize64 -Sum).Sum) / 1MB, 1)
        CpuSeconds = [math]::Round((($procs | Measure-Object CPU -Sum).Sum), 2)
    }
}

$db = Join-Path $env:LOCALAPPDATA 'Hawkbyte\hawkbyte.db'
$mode = if ($WithWindow) { 'with window (normal launch)' } else { 'tray-only (--startup)' }
$proc = if ($WithWindow) { Start-Process -FilePath $Exe -PassThru } else { Start-Process -FilePath $Exe -ArgumentList '--startup' -PassThru }
try {
    Start-Sleep -Seconds 4
    if ($proc.HasExited) { throw "App exited immediately with code $($proc.ExitCode)" }
    Write-Host "started $mode, pid $($proc.Id)"
    $a = Measure-Tree $proc.Id
    Start-Sleep -Seconds $Seconds
    if ($proc.HasExited) { throw "App exited during the idle period (code $($proc.ExitCode))" }
    $b = Measure-Tree $proc.Id
    $cpuPct = [math]::Round((($b.CpuSeconds - $a.CpuSeconds) / $Seconds) * 100 / [Environment]::ProcessorCount, 3)
    Write-Host ("{0}: {1} process(es), working set {2} MB, private {3} MB, CPU {4}% of the machine over {5}s" -f $mode, $b.Processes, $b.WorkingSetMB, $b.PrivateMB, $cpuPct, $Seconds)
    Write-Host ("database exists: {0}" -f (Test-Path -LiteralPath $db))
    [ordered]@{ Mode = $mode; Usage = $b; CpuPercent = $cpuPct; Db = (Test-Path -LiteralPath $db) }
}
finally {
    if ($proc -and -not $proc.HasExited) {
        Stop-Process -Id $proc.Id -ErrorAction SilentlyContinue
        Write-Host "stopped pid $($proc.Id)"
    }
}
