; Wink — the Program Files installer (the layout 2.6.18 shipped with: one admin prompt, a real uninstaller
; in the Settings app). Run with /S it installs silently, which is how the in-app updater hands over.
; 2.7.0 adds: it closes the running copy first (a locked Wink.exe made silent updates fail), it opens the
; Wink Phone LAN port in Windows Firewall for the local network only, and it starts the new copy as the
; signed-in user (through Explorer, so the app is never left running elevated — an elevated window would
; refuse files dragged from Explorer).
Unicode true
!define NAME "Wink"
!define EXE "Wink.exe"
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wink"
!define FWRULE "Wink Phone"

Name "${NAME}"
OutFile "..\dist\Wink-Setup.exe"
InstallDir "$PROGRAMFILES64\Wink"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
Icon "..\src-tauri\icons\icon.ico"
UninstallIcon "..\src-tauri\icons\icon.ico"
Caption "${NAME} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "${NAME}"
VIAddVersionKey FileDescription "${NAME} setup"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey LegalCopyright "MIT License"
Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section "Install"
  ; close the running copy (only the app, never its process tree: the updater that started us is its child)
  nsExec::Exec 'taskkill /F /IM "${EXE}"'
  Pop $0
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

  SetOutPath "$INSTDIR"
  File "/oname=${EXE}" "..\src-tauri\target\release\wink.exe"
  WriteUninstaller "$INSTDIR\Uninstall Wink.exe"
  CreateShortCut "$DESKTOP\Wink.lnk" "$INSTDIR\${EXE}"
  CreateDirectory "$SMPROGRAMS\Wink"
  CreateShortCut "$SMPROGRAMS\Wink\Wink.lnk" "$INSTDIR\${EXE}"
  CreateShortCut "$SMPROGRAMS\Wink\Uninstall Wink.lnk" "$INSTDIR\Uninstall Wink.exe"
  WriteRegStr HKLM "${UNKEY}" "DisplayName" "${NAME}"
  WriteRegStr HKLM "${UNKEY}" "UninstallString" '"$INSTDIR\Uninstall Wink.exe"'
  WriteRegStr HKLM "${UNKEY}" "QuietUninstallString" '"$INSTDIR\Uninstall Wink.exe" /S'
  WriteRegStr HKLM "${UNKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNKEY}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKLM "${UNKEY}" "Publisher" "Wink"
  WriteRegDWORD HKLM "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNKEY}" "NoRepair" 1

  ; Wink Phone: the phone may reach this PC directly over the home network (TCP 47821, UDP 47822
  ; discovery). Only the local subnet, only this program.
  nsExec::Exec `netsh advfirewall firewall delete rule name="${FWRULE}"`
  Pop $0
  nsExec::Exec `netsh advfirewall firewall add rule name="${FWRULE}" dir=in action=allow program="$INSTDIR\${EXE}" enable=yes profile=any remoteip=localsubnet`
  Pop $0

  ; start the new copy as the signed-in user, not elevated like this installer
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\${EXE}"'
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /F /IM "${EXE}"'
  Pop $0
  Sleep 600
  nsExec::Exec `netsh advfirewall firewall delete rule name="${FWRULE}"`
  Pop $0
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\Uninstall Wink.exe"
  RMDir "$INSTDIR"
  Delete "$DESKTOP\Wink.lnk"
  RMDir /r "$SMPROGRAMS\Wink"
  DeleteRegKey HKLM "${UNKEY}"
SectionEnd
