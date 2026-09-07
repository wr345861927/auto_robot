!macro NSIS_HOOK_POSTINSTALL
  DetailPrint "Checking Microsoft Visual C++ runtime..."
  ExecWait '"$INSTDIR\prerequisites\VC_redist.x64.exe" /install /quiet /norestart' $0
  ${If} $0 == 3010
    SetRebootFlag true
  ${ElseIf} $0 != 0
  ${AndIf} $0 != 1638
    MessageBox MB_ICONEXCLAMATION|MB_OK "Visual C++ runtime installation returned $0. Run prerequisites\VC_redist.x64.exe before using OCR."
  ${EndIf}
!macroend

