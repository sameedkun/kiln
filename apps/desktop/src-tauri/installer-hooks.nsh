; What Kiln's installer does around Tauri's file changes (ADR 0093 §4, §5). Kiln's daemon and
; supervisors run from the folder being replaced, so they stop first and start again after.
; $RemoveEverything and $KeepData come from the uninstaller's own page (installer.nsi).

Var FreshInstall ; 1: no Kiln was in this folder before

; A program still in use, such as `kiln mcp` an editor runs, can't be written over, but it can
; be renamed: it carries on from the old file, which the next setup deletes (ADR 0096 §5).
!macro MOVE_ASIDE_IF_USED NAME
  ${If} ${FileExists} "$INSTDIR\${NAME}"
    ClearErrors
    FileOpen $0 "$INSTDIR\${NAME}" a
    ${If} ${Errors}
      GetTempFileName $1 "$INSTDIR"
      Delete $1
      ClearErrors
      Rename "$INSTDIR\${NAME}" "$1.old"
    ${Else}
      FileClose $0
    ${EndIf}
    ClearErrors
  ${EndIf}
!macroend

; A line in Kiln's own log of its shutdowns, if it has a folder for it: a silent setup shows its
; steps to nobody.
!macro KILN_NOTE TEXT
  Push $8
  ClearErrors
  FileOpen $8 "$LOCALAPPDATA\Kiln\logs\shutdown.log" a
  ${IfNot} ${Errors}
    FileSeek $8 0 END
    FileWrite $8 "setup: ${TEXT}$\r$\n"
    FileClose $8
  ${EndIf}
  ClearErrors
  Pop $8
!macroend

; `kiln shutdown`, its exit code in $0. It gets this program's number: until this has ended,
; however it does, nothing starts Kiln in the folder it works on (ADR 0117). An older kiln doesn't
; look at it.
!macro KILN_SHUTDOWN
  System::Call 'kernel32::GetCurrentProcessId() i .r0'
  System::Call 'kernel32::SetEnvironmentVariable(t "KILN_SETUP_PID", t "$0")'
  nsExec::ExecToLog '"$INSTDIR\kiln.exe" shutdown'
  Pop $0
  System::Call 'kernel32::SetEnvironmentVariable(t "KILN_SETUP_PID", i 0)'
  !insertmacro KILN_NOTE "kiln shutdown ended with $0"
!macroend

; The files are in place: Kiln may start again.
!macro KILN_MAY_START
  Delete "$APPDATA\Kiln\locks\setup"
!macroend

; Before files are copied: an earlier Kiln in this folder stops.
!macro NSIS_HOOK_PREINSTALL
  StrCpy $FreshInstall 1
  Delete "$INSTDIR\*.old"
  ${If} ${FileExists} "$INSTDIR\kiln.exe"
    StrCpy $FreshInstall 0
    DetailPrint "Stopping Kiln..."
    !insertmacro KILN_SHUTDOWN
    ; "error" means kiln.exe couldn't start at all (a broken install): carry on and repair it.
    ${If} $0 != "0"
    ${AndIf} $0 != "error"
      MessageBox MB_ICONSTOP "Kiln is still running and couldn't be stopped, so nothing was changed. Quit Kiln and try again." /SD IDOK
      ; An update from the app closed it, so it comes back as it was.
      ${If} $UpdateMode = 1
        nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" ""
      ${EndIf}
      Abort
    ${EndIf}
    !insertmacro MOVE_ASIDE_IF_USED "kiln.exe"
    !insertmacro MOVE_ASIDE_IF_USED "kilnd.exe"
    !insertmacro MOVE_ASIDE_IF_USED "kiln-supervisor.exe"
    !insertmacro MOVE_ASIDE_IF_USED "kiln-helper.exe"
    !insertmacro MOVE_ASIDE_IF_USED "kiln-shim.exe"
  ${EndIf}
!macroend

; After files are copied, on a PC that already uses Kiln: a copy running from another folder
; (a build in target) stops too, then the services that should run start from this one.
!macro NSIS_HOOK_POSTINSTALL
  !insertmacro KILN_MAY_START
  ${If} ${FileExists} "$APPDATA\Kiln\state.db"
    nsExec::ExecToLog '"$INSTDIR\kiln.exe" shutdown'
    Pop $0
    ; php, node and the others in the user's terminals are copies of kiln-shim.exe.
    nsExec::ExecToLog '"$INSTDIR\kiln.exe" shims refresh'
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
  Delete "$INSTDIR\*.old"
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
    !insertmacro KILN_SHUTDOWN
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
