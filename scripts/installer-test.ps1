#Requires -Version 7
<#
.SYNOPSIS
  Installs the built installer silently, checks what it promises, runs the installed app, then
  uninstalls and checks nothing is left behind. Needs two UAC approvals (install, uninstall).
.DESCRIPTION
  Refuses to run if Hawkbyte is already installed. The installed app is run with an isolated
  temporary data folder so no real history is touched. A throwaway "start with Windows" value is
  planted for the current user to prove the uninstaller removes it; it is removed again regardless.
#>
[CmdletBinding()]
param(
    [string]$Installer = '',
    [string]$Built = (Join-Path (Split-Path -Parent $PSScriptRoot) 'target\release')
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib\BundleStamp.ps1')
$version = (Get-Content -LiteralPath (Join-Path (Split-Path -Parent $PSScriptRoot) 'src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json).version
if (-not $Installer) { $Installer = Join-Path (Split-Path -Parent $PSScriptRoot) "target\release\bundle\nsis\Hawkbyte_${version}_x64-setup.exe" }
if (-not (Test-Path -LiteralPath $Installer)) { throw "Build the installer first (missing $Installer)" }
$root = Split-Path -Parent $PSScriptRoot
$installDir = Join-Path $env:ProgramFiles 'Hawkbyte'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$results = [System.Collections.Generic.List[object]]::new()
function Check([bool]$ok, [string]$what, [string]$extra = '') {
    $results.Add([pscustomobject]@{ Ok = $ok; What = $what })
    Write-Host ("  [{0}] {1}{2}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $what, $(if ($extra) { " ($extra)" } else { '' }))
}
function Get-UninstallEntries {
    $paths = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall', 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
    foreach ($p in $paths) {
        if (Test-Path $p) {
            Get-ChildItem $p -ErrorAction SilentlyContinue | ForEach-Object {
                $props = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue
                if ($props.DisplayName -eq 'Hawkbyte') { [pscustomobject]@{ Key = $_.PSPath; Props = $props } }
            }
        }
    }
}
function Invoke-Elevated([string]$File, [string]$Arguments) {
    $p = Start-Process -FilePath $File -ArgumentList $Arguments -Verb RunAs -Wait -PassThru
    $p.ExitCode
}

# ---- safety: never touch a real installation
if ((Test-Path -LiteralPath $installDir) -or @(Get-UninstallEntries).Count -gt 0) {
    throw 'Hawkbyte already seems to be installed on this PC. Uninstall it first; this test will not overwrite it.'
}
if (@(Get-Process hawkbyte, hawkbyte-collector -ErrorAction SilentlyContinue).Count -gt 0) { throw 'Close any running Hawkbyte first.' }

$hadRunValue = $null -ne (Get-ItemProperty -Path $runKey -Name 'Hawkbyte' -ErrorAction SilentlyContinue)
$installed = $false
$envKey = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
$pathBefore = (Get-Item $envKey).GetValue('Path', '', 'DoNotExpandEnvironmentNames')
try {
    Write-Host '1. install (approve the UAC prompt)'
    $code = Invoke-Elevated $Installer '/S'
    Check ($code -eq 0) 'installer exited successfully' "exit code $code"
    $installed = $true
    Start-Sleep -Seconds 3

    Write-Host '2. what was installed'
    $app = Join-Path $installDir 'hawkbyte.exe'
    $col = Join-Path $installDir 'hawkbyte-collector.exe'
    Check (Test-Path -LiteralPath $app) 'hawkbyte.exe is in Program Files'
    Check (Test-Path -LiteralPath $col) 'hawkbyte-collector.exe is next to it'
    Check (Test-Path -LiteralPath (Join-Path $installDir 'uninstall.exe')) 'an uninstaller was installed'
    # -Built '' skips this: an installer built elsewhere (a release download) cannot match a local build.
    if ($Built -and (Test-Path -LiteralPath $app) -and (Test-Path -LiteralPath $col)) {
        # The bundler stamps the package type (3 bytes) into the copy it packages; nothing else may differ.
        $exact = (Get-FileHash $app).Hash -eq (Get-FileHash (Join-Path $Built 'hawkbyte.exe')).Hash
        $stampOnly = $exact -or (Test-OnlyBundleStamp ([IO.File]::ReadAllBytes($app)) ([IO.File]::ReadAllBytes((Join-Path $Built 'hawkbyte.exe'))))
        Check $stampOnly 'installed app matches the build' $(if ($exact) { 'identical' } elseif ($stampOnly) { 'differs only by the bundler''s 3-byte package-type stamp' } else { 'UNEXPECTED DIFFERENCE' })
        Check ((Get-FileHash $col).Hash -eq (Get-FileHash (Join-Path $Built 'hawkbyte-collector.exe')).Hash) 'installed collector is byte-identical to the build'
    }
    $cli = Join-Path $installDir 'hawkbyte-cli.exe'
    Check (Test-Path -LiteralPath $cli) 'the command-line tool is installed'
    if (Test-Path -LiteralPath $cli) {
        $out = & $cli version 2>&1 | Out-String
        Check ($LASTEXITCODE -eq 0 -and $out -match [regex]::Escape($version)) 'the command-line tool runs and shows the version' $out.Trim()
    }
    $bin = Join-Path $installDir 'bin'
    $pathNow = (Get-Item $envKey).GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    Check (($pathNow -split ';') -contains $bin) 'the hawkbyte command folder is on PATH'
    $viaName = & (Join-Path $bin 'hawkbyte.cmd') version 2>&1 | Out-String
    Check ($viaName -match 'Rajesh Kumar G') 'the hawkbyte launcher runs the command-line tool'
    # normal users must not be able to replace the elevated helper
    $acl = Get-Acl -LiteralPath $col
    $usersWrite = $acl.Access | Where-Object {
        $_.AccessControlType -eq 'Allow' -and $_.IdentityReference -match '(\\Users|Authenticated Users|Everyone)$' -and
        ($_.FileSystemRights -match 'Write|Modify|FullControl')
    }
    Check (-not $usersWrite) 'ordinary users cannot modify the installed collector (no write access)'
    $entries = @(Get-UninstallEntries)
    Check ($entries.Count -eq 1) 'one Add/Remove Programs entry' "$($entries.Count) found"
    if ($entries.Count -eq 1) {
        $e = $entries[0].Props
        Check ($e.DisplayVersion -eq $version) "it shows version $version" $e.DisplayVersion
        Check ($e.Publisher -eq 'Rajesh Kumar G') 'it names the publisher' $e.Publisher
        Check ([bool]$e.UninstallString) 'it has an uninstall command'
    }
    $startMenu = @(Get-ChildItem -LiteralPath (Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs') -Recurse -Filter 'Hawkbyte*.lnk' -ErrorAction SilentlyContinue)
    Check ($startMenu.Count -ge 1) 'a Start menu shortcut exists'

    Write-Host '3. the installed app works (isolated data folder)'
    $out = & node (Join-Path $root 'scripts\e2e-app.mjs') $app '--skip-capture' 2>&1 | Out-String
    $passed = [regex]::Match($out, 'RESULT: (PASS|FAIL) \((\d+)/(\d+)').Groups
    Check ($passed[1].Value -eq 'PASS') 'the installed copy passes the real-window test' "$($passed[2].Value)/$($passed[3].Value) checks"
    Check (@(Get-Process hawkbyte -ErrorAction SilentlyContinue).Count -eq 0) 'the test left no Hawkbyte process running'

    Write-Host '4. uninstall (approve the UAC prompt)'
    Set-ItemProperty -Path $runKey -Name 'Hawkbyte' -Value '"C:\\test\\hawkbyte.exe" --startup'   # throwaway entry
    $uninst = Join-Path $installDir 'uninstall.exe'
    $code2 = Invoke-Elevated $uninst '/S'
    Check ($code2 -eq 0) 'uninstaller exited successfully' "exit code $code2"
    $deadline = (Get-Date).AddSeconds(60)
    while ((Test-Path -LiteralPath $app) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }   # NSIS finishes from a temp copy
    Start-Sleep -Seconds 2
    $installed = $false

    Write-Host '5. nothing left behind'
    Check (-not (Test-Path -LiteralPath $app)) 'hawkbyte.exe was removed'
    Check (-not (Test-Path -LiteralPath $col)) 'the collector was removed'
    Check (-not (Test-Path -LiteralPath $installDir) -or @(Get-ChildItem -LiteralPath $installDir -Force -ErrorAction SilentlyContinue).Count -eq 0) 'the install folder is gone or empty'
    Check ((Get-Item $envKey).GetValue('Path', '', 'DoNotExpandEnvironmentNames') -ceq $pathBefore) 'PATH is exactly as it was before installing'
    Check (@(Get-UninstallEntries).Count -eq 0) 'the Add/Remove Programs entry was removed'
    $startMenuAfter = @(Get-ChildItem -LiteralPath (Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs') -Recurse -Filter 'Hawkbyte*.lnk' -ErrorAction SilentlyContinue)
    Check ($startMenuAfter.Count -eq 0) 'the Start menu shortcut was removed'
    Check ($null -eq (Get-ItemProperty -Path $runKey -Name 'Hawkbyte' -ErrorAction SilentlyContinue)) 'the "start with Windows" entry was removed by the uninstaller'
    Check (@(Get-Process hawkbyte, hawkbyte-collector -ErrorAction SilentlyContinue).Count -eq 0) 'no Hawkbyte process is left'
}
finally {
    # restore the user's own state, whatever happened above
    if (-not $hadRunValue) { Remove-ItemProperty -Path $runKey -Name 'Hawkbyte' -ErrorAction SilentlyContinue }
    if ($installed) { Write-Host "NOTE: Hawkbyte is still installed ($installDir). Remove it from Settings > Apps." -ForegroundColor Yellow }
}

$failed = @($results | Where-Object { -not $_.Ok })
Write-Host ("`n{0}/{1} checks passed" -f ($results.Count - $failed.Count), $results.Count)
if ($failed.Count) { $failed | ForEach-Object { Write-Host "FAIL: $($_.What)" -ForegroundColor Red }; exit 1 }
Write-Host 'INSTALLER TEST PASSED' -ForegroundColor Green
