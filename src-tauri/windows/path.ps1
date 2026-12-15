# Adds or removes one folder in the PATH variable. Used by the installer and uninstaller.
# Reads the value without expanding %VARIABLES% and writes it back with the same registry type,
# so other entries stay exactly as they were.
param(
    [Parameter(Mandatory)][ValidateSet('add', 'remove')][string]$Action,
    [Parameter(Mandatory)][string]$Folder,
    # Tests point this at a scratch key under HKCU instead of the machine environment.
    [string]$Key = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
)
$ErrorActionPreference = 'Stop'

$hive, $sub = $Key -split ':\\', 2
$root = if ($hive -eq 'HKLM') { [Microsoft.Win32.Registry]::LocalMachine } else { [Microsoft.Win32.Registry]::CurrentUser }
$env = $root.OpenSubKey($sub, $true)
if (-not $env) { exit 1 }
try {
    $current = [string]$env.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    # Never rewrite a PATH we could not read: that would wipe it.
    if (-not $current) { exit 0 }
    $kind = $env.GetValueKind('Path')
    $parts = @($current -split ';' | Where-Object { $_ })
    $want = $Folder.TrimEnd('\')
    $others = @($parts | Where-Object { $_.TrimEnd('\') -ne $want })
    $next = if ($Action -eq 'add') { if ($others.Count -ne $parts.Count) { return } else { $parts + $want } } else { $others }
    if ($next.Count -eq $parts.Count -and $Action -eq 'remove') { return }
    $env.SetValue('Path', ($next -join ';'), $kind)
}
finally { $env.Dispose() }

# Tell Explorer the environment changed, so newly opened terminals see it.
if ($hive -eq 'HKLM') {
    [Environment]::SetEnvironmentVariable('HAWKBYTE_PATH_REFRESH', $null, 'Machine')
}
