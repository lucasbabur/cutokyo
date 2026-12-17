; A terminal opened by Resume keeps cutokyo.exe running for as long as that session
; lasts, and Windows refuses to overwrite a running program (a silent install skips it
; without a word). It does allow renaming one, so move it aside first. The leftover goes
; away with the next update or uninstall.
!macro NSIS_HOOK_PREINSTALL
  Delete "$INSTDIR\cutokyo.exe.old"
  Rename "$INSTDIR\cutokyo.exe" "$INSTDIR\cutokyo.exe.old"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  Delete "$INSTDIR\cutokyo.exe.old"
!macroend
