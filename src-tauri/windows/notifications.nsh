!macro NSIS_HOOK_POSTINSTALL
  nsExec::ExecToLog '"$INSTDIR\tarcsweb-desktop.exe" --register-notifications'
  Pop $0
  ${If} $0 != 0
    DetailPrint "Could not register Windows notifications ($0)"
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\${BUNDLEID}"
!macroend
