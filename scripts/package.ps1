#Requires -Version 7
<#
.SYNOPSIS
  Builds the release installer and its checksum file.
.DESCRIPTION
  1. builds the UI bundle (production, no sample data)
  2. builds the elevated collector
  3. builds the app and wraps both into a per-machine NSIS installer
  4. writes SHA256SUMS.txt and prints the fields for site/release.json

  The first run downloads NSIS (hash-checked by the Tauri bundler). The installer is not
  code-signed; say so wherever it is offered, and publish the checksum with it.
.PARAMETER Repo
  Repository URL used to print a ready-to-paste release.json (for example https://github.com/<owner>/hawkbyte).
#>
[CmdletBinding()]
param([string]$Repo = 'https://github.com/<owner>/hawkbyte')

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Invoke-Step([string]$Name, [scriptblock]$Body) {
    Write-Host "== $Name" -ForegroundColor Cyan
    & $Body
    if ($LASTEXITCODE -ne 0) { throw "$Name failed (exit $LASTEXITCODE)" }
}

$conf = Get-Content -LiteralPath 'src-tauri\tauri.conf.json' -Raw | ConvertFrom-Json
$version = $conf.version

Invoke-Step 'UI bundle (production)' { Push-Location ui; try { node build.mjs } finally { Pop-Location } }
if ((Get-Content ui\dist\app.js -Raw) -match 'Home WiFi') { throw 'The production bundle contains preview sample data.' }
Invoke-Step 'collector and command-line tool' { cargo build --release -p hawkbyte-collector -p hawkbyte-cli }
Invoke-Step 'app + installer' { & .\ui\node_modules\.bin\tauri.cmd build --bundles nsis }

$installer = Get-ChildItem 'target\release\bundle\nsis' -Filter "Hawkbyte_${version}_x64-setup.exe" | Select-Object -First 1
if (-not $installer) { throw "Installer for version $version was not produced." }
$hash = (Get-FileHash -LiteralPath $installer.FullName -Algorithm SHA256).Hash.ToLowerInvariant()

$sums = Join-Path $installer.DirectoryName 'SHA256SUMS.txt'
"$hash  $($installer.Name)" | Set-Content -LiteralPath $sums -Encoding ascii
Write-Host "`nInstaller : $($installer.FullName)"
Write-Host ("Size      : {0:N0} bytes ({1:N2} MB)" -f $installer.Length, ($installer.Length / 1MB))
Write-Host "SHA-256   : $hash"
Write-Host "Checksums : $sums"
Write-Host "`nsite/release.json once the file is uploaded to a GitHub release (v$version):" -ForegroundColor Yellow
[ordered]@{
    status  = 'released'
    repo    = $Repo
    version = $version
    url     = "$Repo/releases/download/v$version/$($installer.Name)"
    sha256  = $hash
    bytes   = $installer.Length
} | ConvertTo-Json
