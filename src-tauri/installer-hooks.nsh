; Snow for Windows — installer hooks (Tauri NSIS).
; Uninstall: remove the "Start with Windows" entry so nothing points at a deleted exe.
!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "SnowForWindows"
!macroend
