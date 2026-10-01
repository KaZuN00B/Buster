; The background service (Settings > General > Background service) runs this program, so it is stopped while the files are
; replaced, started again afterwards if it is installed, and removed with the program. Nothing is left behind.
!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec 'sc.exe stop BusterIndexer'
  Pop $0
  Sleep 1500
!macroend

!macro NSIS_HOOK_POSTINSTALL
  nsExec::Exec 'sc.exe start BusterIndexer'
  Pop $0
!macroend

; Removes the sign-in task that Settings > General > "Start with Windows" creates, so uninstalling leaves nothing behind.
!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec 'schtasks.exe /Delete /TN "Buster" /F'
  Pop $0
  nsExec::Exec 'sc.exe stop BusterIndexer'
  Pop $0
  Sleep 1500
  nsExec::Exec 'sc.exe delete BusterIndexer'
  Pop $0
!macroend
