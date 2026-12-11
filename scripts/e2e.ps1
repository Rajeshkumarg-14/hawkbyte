#Requires -Version 7
<#
.SYNOPSIS
  Full check: format, lint, unit and integration tests, then the elevated end-to-end capture test.
.DESCRIPTION
  The last step needs Administrator rights (ETW). It downloads 30 MB from speed.cloudflare.com and
  verifies that bytes flow correctly through capture, process lookup, SQLite and the app/Wi-Fi queries.
#>
[CmdletBinding()]
param([switch]$SkipE2E)

$ErrorActionPreference = 'Stop'
Set-Location (Split-Path -Parent $PSScriptRoot)

function Invoke-Step([string]$Name, [scriptblock]$Body) {
    Write-Host "== $Name" -ForegroundColor Cyan
    & $Body
    if ($LASTEXITCODE -ne 0) { throw "$Name failed (exit $LASTEXITCODE)" }
}

Invoke-Step 'cargo fmt'    { cargo fmt --all -- --check }
Invoke-Step 'cargo clippy' { cargo clippy --workspace --all-targets -- -D warnings }
Invoke-Step 'cargo test'   { cargo test --workspace }

if ($SkipE2E) { Write-Host 'E2E skipped.'; return }

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) { throw 'The end-to-end test needs an elevated PowerShell (ETW). Re-run as Administrator, or pass -SkipE2E.' }

Invoke-Step 'end-to-end capture test' { cargo run -q -p hawkbyte-win --example e2e_capture }
Write-Host 'ALL CHECKS PASSED' -ForegroundColor Green
