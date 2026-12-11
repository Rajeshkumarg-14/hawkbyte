#Requires -Version 7
# Unit test for scripts\lib\BundleStamp.ps1 (no installer, no admin rights).
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib\BundleStamp.ps1')

$marker = [Text.Encoding]::ASCII.GetBytes('__TAURI_BUNDLE_TYPE_VAR_')
function New-Fake([string]$stamp) {
    $prefix = [byte[]](1..200 | ForEach-Object { $_ % 251 })
    $suffix = [byte[]](1..300 | ForEach-Object { ($_ * 7) % 251 })
    [byte[]]($prefix + $marker + [Text.Encoding]::ASCII.GetBytes($stamp) + $suffix)
}
$fails = 0
function Expect([bool]$actual, [bool]$expected, [string]$what) {
    $ok = $actual -eq $expected
    if (-not $ok) { $script:fails++ }
    Write-Host ("  [{0}] {1}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $what)
}

$built = New-Fake 'UNK'
Expect (Test-OnlyBundleStamp (New-Fake 'UNK') $built) $true  'identical files'
Expect (Test-OnlyBundleStamp (New-Fake 'NSS') $built) $true  'only the 3-byte package-type stamp differs'
Expect (Test-OnlyBundleStamp (New-Fake 'MSI') $built) $true  'any stamp value is accepted'

$tampered = New-Fake 'NSS'; $tampered[10] = [byte]($tampered[10] -bxor 0xFF)
Expect (Test-OnlyBundleStamp $tampered $built) $false 'a changed byte before the stamp is rejected'
$tampered2 = New-Fake 'NSS'; $tampered2[$tampered2.Length - 1] = [byte]($tampered2[$tampered2.Length - 1] -bxor 0xFF)
Expect (Test-OnlyBundleStamp $tampered2 $built) $false 'a changed byte after the stamp is rejected'
$stampPlus = New-Fake 'NSS'; $stampPlus[200 + $marker.Length + 3] = [byte]($stampPlus[200 + $marker.Length + 3] -bxor 0xFF)
Expect (Test-OnlyBundleStamp $stampPlus $built) $false 'a change just past the 3 stamp bytes is rejected'
Expect (Test-OnlyBundleStamp ([byte[]]($built + 0)) $built) $false 'a different size is rejected'
Expect (Test-OnlyBundleStamp ([byte[]](1..50)) ([byte[]](1..50))) $false 'a file without the marker is not accepted as stamped'

if ($fails) { Write-Host "$fails FAILED" -ForegroundColor Red; exit 1 }
Write-Host 'BUNDLE STAMP TEST PASSED' -ForegroundColor Green
