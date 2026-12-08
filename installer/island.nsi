; Wink — per-user, one-click installer. Run with /S it installs without showing anything (that is how updates arrive).
; The file keeps the name Peeky-Setup.exe on purpose: the updaters shipped before 2.4 fetch exactly that name, so the
; rename must not cut them off (the release adds a Wink-Setup.exe copy for everyone else). An installer dropped by
; the old Peeky updater hands over to <install dir>\Peeky.exe, so a copy under that name is left in place too —
; it is the same new binary, just under the old name, and it disappears on the next uninstall.
Unicode true
!define NAME "Wink"
!define EXE "Wink.exe"
!define OLD_EXE "Peeky.exe"
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wink"
!define OLD_UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Peeky"
!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${NAME}"
OutFile "..\dist\Peeky-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\Wink"
RequestExecutionLevel user
SetCompressor /SOLID lzma
Icon "..\src-tauri\icons\icon.ico"
UninstallIcon "..\src-tauri\icons\icon.ico"
ShowInstDetails nevershow
AutoCloseWindow true
Caption "${NAME} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME} installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT License"
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section "Install"
  ; Close whatever copy is running, under its current or an earlier name. Only the app itself, never its
  ; process tree: an update is started by the app, so this installer is one of its children (with /T it
  ; closed itself and the update never happened).
  nsExec::Exec 'taskkill /F /IM "${EXE}"'
  Pop $0
  nsExec::Exec 'taskkill /F /IM "${OLD_EXE}"'
  Pop $0
  nsExec::Exec 'taskkill /F /IM "Qazi Island.exe"'
  Pop $0
  ; wait (up to 8 s) until the old files can be replaced
  StrCpy $1 0
  free_wait:
    Sleep 250
    IfFileExists "$INSTDIR\${EXE}" 0 free_done
    ClearErrors
    Delete "$INSTDIR\${EXE}"
    IfErrors 0 free_done
    IntOp $1 $1 + 1
    IntCmp $1 32 free_done
    nsExec::Exec 'taskkill /F /IM "${EXE}"'
    Pop $0
    Goto free_wait
  free_done:
  ; earlier names are replaced: their shortcuts, Run entries and uninstall keys are taken out so nothing
  ; boots twice. The Peeky program folder itself is left alone — it may be exactly where /D puts us.
  Delete "$SMPROGRAMS\Peeky.lnk"
  Delete "$SMPROGRAMS\Qazi Island.lnk"
  DeleteRegValue HKCU "${RUN}" "Peeky"
  DeleteRegValue HKCU "${RUN}" "Qazi Island"
  DeleteRegKey HKCU "${OLD_UNKEY}"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\QaziIsland"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\d0c3e6a1-886d-5c4f-9c9e-ecc7654a4d1f"
  RMDir /r "$LOCALAPPDATA\Programs\qazi-island"
  RMDir /r "$LOCALAPPDATA\Programs\Qazi Island"

  SetOutPath "$INSTDIR"
  File "/oname=${EXE}" "..\src-tauri\target\release\wink.exe"
  ; the alias the pre-2.4 updaters hand over to (and which this very installer may have been started by)
  CopyFiles /SILENT "$INSTDIR\${EXE}" "$INSTDIR\${OLD_EXE}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortCut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\${EXE}"
  ; boot with Windows again: installs used to delete the old Run entries without writing this one
  WriteRegStr HKCU "${RUN}" "${NAME}" '"$INSTDIR\${EXE}"'
  WriteRegStr HKCU "${UNKEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "Publisher" "Sahand Marami"
  WriteRegStr HKCU "${UNKEY}" "URLInfoAbout" "https://github.com/sahandmarami/wink"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
  Exec '"$INSTDIR\${EXE}"'
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /F /IM "${EXE}"'
  Pop $0
  nsExec::Exec 'taskkill /F /IM "${OLD_EXE}"'
  Pop $0
  Sleep 600
  Delete "$SMPROGRAMS\${NAME}.lnk"
  Delete "$SMPROGRAMS\Peeky.lnk"
  DeleteRegValue HKCU "${RUN}" "${NAME}"
  DeleteRegValue HKCU "${RUN}" "Peeky"
  DeleteRegKey HKCU "${UNKEY}"
  DeleteRegKey HKCU "${OLD_UNKEY}"
  RMDir /r "$INSTDIR"
SectionEnd
