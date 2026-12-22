; What Kiln's installer does around Tauri's file changes (ADR 0093 §4, §5). Kiln's daemon and
; supervisors run from the folder being replaced, so they stop first and start again after.
; $RemoveEverything and $KeepData come from the uninstaller's own page (installer.nsi).

Var FreshInstall ; 1: no Kiln was in this folder before

; Before files are copied: an earlier Kiln in this folder stops.
!macro NSIS_HOOK_PREINSTALL
  StrCpy $FreshInstall 1
  ${If} ${FileExists} "$INSTDIR\kiln.exe"
    StrCpy $FreshInstall 0
    DetailPrint "Stopping Kiln..."
    nsExec::ExecToLog '"$INSTDIR\kiln.exe" shutdown'
    Pop $0
    ; "error" means kiln.exe couldn't start at all (a broken install): carry on and repair it.
    ${If} $0 != "0"
    ${AndIf} $0 != "error"
      MessageBox MB_ICONSTOP "Kiln is still running and couldn't be stopped, so nothing was changed. Quit Kiln and try again." /SD IDOK
      Abort
    ${EndIf}
  ${EndIf}
!macroend

; After files are copied, on a PC that already uses Kiln: a copy running from another folder
; (a build in target) stops too, then the services that should run start from this one.
!macro NSIS_HOOK_POSTINSTALL
  ${If} ${FileExists} "$APPDATA\Kiln\state.db"
    nsExec::ExecToLog '"$INSTDIR\kiln.exe" shutdown'
    Pop $0
    DetailPrint "Starting Kiln's services..."
    nsExec::ExecToLog '"$INSTDIR\kiln.exe" services resume'
    Pop $0
    ${If} $0 != "0"
      DetailPrint "Some services didn't start. Kiln is installed: its Services page says which."
    ${EndIf}
  ${EndIf}
  ; The kiln command in every new terminal, as a change Kiln records and can undo (ADR 0093 §8).
  ; Not on an upgrade: someone who turned it off keeps it off.
  ${If} $FreshInstall = 1
    nsExec::ExecToLog '"$INSTDIR\kiln.exe" path on --yes'
    Pop $0
    ${If} $0 != "0"
      DetailPrint "The kiln command isn't on your PATH. Run kiln path on from $INSTDIR to add it."
    ${EndIf}
  ${EndIf}
!macroend

; Before files are deleted: programs only (and always for an update) stops Kiln; everything
; runs `kiln uninstall`, and keeps the programs if that fails, so it can be run again.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $RemoveEverything = 1
  ${AndIf} $UpdateMode <> 1
    SetDetailsView show
    DetailPrint "Undoing what Kiln set up..."
    ${If} $KeepData = 1
      nsExec::ExecToLog '"$INSTDIR\kiln.exe" uninstall --yes --keep-data'
    ${Else}
      nsExec::ExecToLog '"$INSTDIR\kiln.exe" uninstall --yes --delete-data'
    ${EndIf}
    Pop $0
    ${If} $0 != "0"
      MessageBox MB_ICONSTOP "Kiln couldn't undo everything it set up, so its programs were left in place. The details list says what went wrong. Fix that, then uninstall again." /SD IDOK
      Abort
    ${EndIf}
  ${ElseIf} ${FileExists} "$INSTDIR\kiln.exe"
    DetailPrint "Stopping Kiln..."
    nsExec::ExecToLog '"$INSTDIR\kiln.exe" shutdown'
    Pop $0
    ${If} $0 != "0"
    ${AndIf} $0 != "error"
      MessageBox MB_ICONSTOP "Kiln is still running and couldn't be stopped, so nothing was removed. Quit Kiln and try again." /SD IDOK
      Abort
    ${EndIf}
    ; The PATH entry is for the programs, so it goes with them.
    ${If} $UpdateMode <> 1
      nsExec::ExecToLog '"$INSTDIR\kiln.exe" path off --yes'
      Pop $0
    ${EndIf}
  ${EndIf}
!macroend
