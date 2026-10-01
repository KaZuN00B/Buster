; Removes the sign-in task that Settings > General > "Start with Windows" creates, so uninstalling leaves nothing behind.
!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec 'schtasks.exe /Delete /TN "Buster" /F'
  Pop $0
!macroend
