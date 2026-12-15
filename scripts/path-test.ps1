#Requires -Version 7
# Tests src-tauri\windows\path.ps1 against a scratch registry key (no admin, real PATH untouched).
$ErrorActionPreference = 'Stop'
$script = Join-Path (Split-Path -Parent $PSScriptRoot) 'src-tauri\windows\path.ps1'
$key = 'HKCU:\Software\HawkbytePathTest'
$original = '%SystemRoot%\system32;C:\Tools;%USERPROFILE%\bin'
$fails = 0
function Get-Raw { (Get-Item $key).GetValue('Path', '', 'DoNotExpandEnvironmentNames') }
function Expect([string]$actual, [string]$wanted, [string]$what) {
    $ok = $actual -ceq $wanted
    if (-not $ok) { $script:fails++ }
    Write-Host ("  [{0}] {1}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $what)
    if (-not $ok) { Write-Host "      got: $actual" }
}
try {
    New-Item -Path $key -Force | Out-Null
    New-ItemProperty -Path $key -Name Path -PropertyType ExpandString -Value $original -Force | Out-Null
    $run = { param($a, $f) powershell.exe -NoProfile -ExecutionPolicy Bypass -File $script $a $f -Key $key }

    & $run add 'C:\Program Files\Hawkbyte\bin'
    Expect (Get-Raw) "$original;C:\Program Files\Hawkbyte\bin" 'add appends and keeps %variables% unexpanded'
    Expect ((Get-Item $key).GetValueKind('Path')) 'ExpandString' 'the value type is unchanged'
    & $run add 'C:\Program Files\Hawkbyte\bin\'
    Expect (Get-Raw) "$original;C:\Program Files\Hawkbyte\bin" 'adding twice does not duplicate'
    & $run remove 'C:\Program Files\Hawkbyte\bin'
    Expect (Get-Raw) $original 'remove restores the original exactly'
    & $run remove 'C:\Not\There'
    Expect (Get-Raw) $original 'removing something absent changes nothing'
    New-ItemProperty -Path $key -Name Path -PropertyType ExpandString -Value '' -Force | Out-Null
    & $run add 'C:\x'
    Expect (Get-Raw) '' 'an unreadable or empty PATH is never overwritten'
}
finally { Remove-Item -Path $key -Force -ErrorAction SilentlyContinue }
if ($fails) { Write-Host "$fails FAILED" -ForegroundColor Red; exit 1 }
Write-Host 'PATH TEST PASSED' -ForegroundColor Green
