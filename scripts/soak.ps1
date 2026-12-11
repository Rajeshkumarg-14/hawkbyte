#Requires -Version 7
<#
.SYNOPSIS
  Memory and resource soak test of the built app.
.DESCRIPTION
  Starts Hawkbyte tray-only in an isolated data folder, then repeatedly opens its window (by
  launching a second copy, which signals the first) and closes it again. After every close the
  web view must be gone and memory, handles and threads must return to the baseline instead of
  creeping up. Also measures idle CPU. Stops only the process it started.
.PARAMETER Cycles
  How many open/close cycles to run (default 8).
.PARAMETER IdleSeconds
  How long to observe the tray-only baseline for CPU use (default 30).
#>
[CmdletBinding()]
param(
    [int]$Cycles = 8,
    [int]$IdleSeconds = 30,
    [string]$Exe = (Join-Path (Split-Path -Parent $PSScriptRoot) 'target\release\hawkbyte.exe'),
    # allowed drift between the first and the last closed-window measurement
    [double]$MaxPrivateGrowthMB = 12,
    [int]$MaxHandleGrowth = 60,
    [int]$MaxThreadGrowth = 6
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $Exe)) { throw "Build first: cargo build --release  (missing $Exe)" }

function Get-Tree([int]$RootId) {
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

function Measure-Tree([int]$RootId, [string]$Label) {
    $procs = @(Get-Tree $RootId)
    $self = $procs | Where-Object Id -eq $RootId
    [pscustomobject]@{
        Label        = $Label
        Processes    = $procs.Count
        PrivateMB    = [math]::Round((($procs | Measure-Object PrivateMemorySize64 -Sum).Sum) / 1MB, 1)
        WorkingSetMB = [math]::Round((($procs | Measure-Object WorkingSet64 -Sum).Sum) / 1MB, 1)
        AppPrivateMB = [math]::Round($self.PrivateMemorySize64 / 1MB, 1)
        Handles      = $self.HandleCount
        Threads      = $self.Threads.Count
        CpuSeconds   = [math]::Round((($procs | Measure-Object CPU -Sum).Sum), 2)
    }
}

$sandbox = Join-Path ([IO.Path]::GetTempPath()) ("hawkbyte-soak-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $sandbox | Out-Null
$oldLocal = $env:LOCALAPPDATA
$env:LOCALAPPDATA = $sandbox          # isolated database and web view profile
$rows = @()
$proc = $null
$failures = @()
try {
    $proc = Start-Process -FilePath $Exe -ArgumentList '--startup' -PassThru
    Start-Sleep -Seconds 4
    if ($proc.HasExited) { throw "App exited immediately (code $($proc.ExitCode))" }
    Write-Host "started tray-only, pid $($proc.Id)"

    # ---- idle baseline (CPU measured over the observation window)
    $a = Measure-Tree $proc.Id 'tray-only start'
    Start-Sleep -Seconds $IdleSeconds
    $b = Measure-Tree $proc.Id 'tray-only baseline'
    $cpuPct = [math]::Round((($b.CpuSeconds - $a.CpuSeconds) / $IdleSeconds) * 100 / [Environment]::ProcessorCount, 3)
    $rows += $b
    Write-Host ("idle: {0} MB private, {1} threads, {2} handles, CPU {3}% of the machine over {4}s" -f $b.PrivateMB, $b.Threads, $b.Handles, $cpuPct, $IdleSeconds)
    if ($cpuPct -gt 1.0) { $failures += "idle CPU $cpuPct% is above 1%" }

    # ---- open / close cycles
    $closed = @()
    for ($i = 1; $i -le $Cycles; $i++) {
        Start-Process -FilePath $Exe | Out-Null              # second copy: signals the first, then exits
        $deadline = (Get-Date).AddSeconds(20)
        do { Start-Sleep -Milliseconds 300; $proc.Refresh() } while ($proc.MainWindowHandle -eq 0 -and (Get-Date) -lt $deadline)
        if ($proc.MainWindowHandle -eq 0) { $failures += "cycle ${i}: the window did not open"; break }
        Start-Sleep -Seconds 4
        $open = Measure-Tree $proc.Id "cycle $i open"
        $rows += $open

        [void]$proc.CloseMainWindow()
        $deadline = (Get-Date).AddSeconds(15)
        do { Start-Sleep -Milliseconds 400 } while (@(Get-Tree $proc.Id).Count -gt 1 -and (Get-Date) -lt $deadline)
        Start-Sleep -Seconds 2
        if ($proc.HasExited) { $failures += "cycle ${i}: closing the window quit the app (it must stay in the tray)"; break }
        $after = Measure-Tree $proc.Id "cycle $i closed"
        $rows += $after
        $closed += $after
        if ($after.Processes -ne 1) { $failures += "cycle ${i}: $($after.Processes - 1) web view process(es) still running after close" }
    }

    if ($closed.Count -ge 2) {
        $first = $closed[0]; $last = $closed[-1]
        $dPriv = [math]::Round($last.PrivateMB - $first.PrivateMB, 1)
        $dHandles = $last.Handles - $first.Handles
        $dThreads = $last.Threads - $first.Threads
        Write-Host ("after {0} cycles (closed vs first closed): private {1:+0.0;-0.0} MB, handles {2:+0;-0}, threads {3:+0;-0}" -f $closed.Count, $dPriv, $dHandles, $dThreads)
        if ($dPriv -gt $MaxPrivateGrowthMB) { $failures += "private memory grew by $dPriv MB (limit $MaxPrivateGrowthMB)" }
        if ($dHandles -gt $MaxHandleGrowth) { $failures += "handle count grew by $dHandles (limit $MaxHandleGrowth)" }
        if ($dThreads -gt $MaxThreadGrowth) { $failures += "thread count grew by $dThreads (limit $MaxThreadGrowth)" }
    }
}
finally {
    if ($proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -ErrorAction SilentlyContinue; Write-Host "stopped pid $($proc.Id)" }
    Start-Sleep -Seconds 2
    $env:LOCALAPPDATA = $oldLocal
    Remove-Item -LiteralPath $sandbox -Recurse -Force -ErrorAction SilentlyContinue
}

$rows | Format-Table Label, Processes, PrivateMB, WorkingSetMB, AppPrivateMB, Handles, Threads -AutoSize
if ($failures.Count) { $failures | ForEach-Object { Write-Host "FAIL: $_" -ForegroundColor Red }; exit 1 }
Write-Host 'SOAK PASSED' -ForegroundColor Green
