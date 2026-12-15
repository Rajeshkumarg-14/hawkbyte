; Extra install and uninstall steps for Hawkbyte (included by Tauri's NSIS template).
;
; The elevated capture helper must not be running while files are replaced or removed. It exits by
; itself when Hawkbyte closes its pipe, so stopping it here only covers an unusual leftover.

!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec 'taskkill /F /IM hawkbyte-collector.exe'
  Pop $0
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; "hawkbyte <command>" in any terminal: only the bin folder (with the launcher) goes on PATH.
  nsExec::Exec '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$INSTDIR\path.ps1" add "$INSTDIR\bin"'
  Pop $0
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$INSTDIR\path.ps1" remove "$INSTDIR\bin"'
  Pop $0
  nsExec::Exec 'taskkill /F /IM hawkbyte-collector.exe'
  Pop $0
  ; Remove the "start with Windows" entry the app may have created for the current user, so an
  ; uninstalled Hawkbyte does not leave a dangling sign-in entry behind.
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Hawkbyte"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "Hawkbyte"
!macroend
