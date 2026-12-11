# Helper for the installer test. The Tauri bundler stamps the package type into the copy of the app
# it packages: the three bytes after the marker below change from "UNK" (unknown) to the installer
# type. That is the ONLY difference expected between the built exe and the installed one.

$script:StampMarker = '__TAURI_BUNDLE_TYPE_VAR_'

<#
.SYNOPSIS
  True when the two files are the same size and differ only in the 3-byte package-type stamp.
#>
function Test-OnlyBundleStamp {
    param([byte[]]$Installed, [byte[]]$Built)
    if ($Installed.Length -ne $Built.Length) { return $false }
    $latin = [Text.Encoding]::Latin1
    $at = $latin.GetString($Built).IndexOf($script:StampMarker, [StringComparison]::Ordinal)
    if ($at -lt 0) { return $false }
    $stamp = $at + $script:StampMarker.Length          # first of the 3 stamp bytes
    for ($i = 0; $i -lt $Built.Length; $i++) {
        if ($Installed[$i] -ne $Built[$i] -and ($i -lt $stamp -or $i -ge $stamp + 3)) { return $false }
    }
    return $true
}
