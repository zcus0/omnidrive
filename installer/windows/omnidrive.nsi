; OmniDrive Windows installer.
;
; Built by makensis in CI. Everything the app needs ships in the archive, so
; this only unpacks, writes shortcuts and registers an uninstaller — there is no
; runtime for it to install.

!include "MUI2.nsh"
!include "FileFunc.nsh"

Name "OmniDrive"
OutFile "OmniDrive-Setup-${VERSION}.exe"
InstallDir "$PROGRAMFILES64\OmniDrive"
InstallDirRegKey HKLM "Software\OmniDrive" "InstallDir"
RequestExecutionLevel admin
Unicode true
SetCompressor /SOLID lzma

!define APPNAME "OmniDrive"
!define PUBLISHER "OmniDrive"
!define URL "https://github.com/zcus0/omnidrive"

Var StartMenuDir

Page directory
Page components
Page instfiles
UninstPage uninstConfirm
UninstPage components

Section "OmniDrive (required)" SecMain
  SectionIn RO

  ; Stage the payload next to the installer, then move it into place.
  SetOutPath "$INSTDIR"
  File /r "payload\*.*"

  ; The app keeps its state outside Program Files so a non-admin user can write
  ; to it and an upgrade does not touch it.
  CreateDirectory "$APPDATA\OmniDrive"

  ; Record where we landed so the uninstaller can find itself later.
  WriteRegStr HKLM "Software\${APPNAME}" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "Software\${APPNAME}" "Version" "${VERSION}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; Start menu shortcut.
  CreateDirectory "$SMPROGRAMS\${StartMenuDir}"
  CreateShortCut "$SMPROGRAMS\${StartMenuDir}\${APPNAME}.lnk" "$INSTDIR\omnidrive.exe"
  CreateShortCut "$SMPROGRAMS\${StartMenuDir}\${APPNAME} CLI.lnk" "cmd.exe" '/K "$INSTDIR\omni.exe" --help'

  ; Add/Remove Programs entry.
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}" \
    "DisplayName" "${APPNAME}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}" \
    "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}" \
    "Publisher" "${PUBLISHER}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}" \
    "URLInfoAbout" "${URL}"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}" \
    "UninstallString" "$INSTDIR\Uninstall.exe"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}" \
    "InstallLocation" "$INSTDIR"
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}" \
    "NoModify" 1
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}" \
    "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}" \
    "EstimatedSize" "$0"
SectionEnd

Section "Desktop shortcut" SecDesktop
  CreateShortCut "$DESKTOP\${APPNAME}.lnk" "$INSTDIR\omnidrive.exe"
SectionEnd

Section "Start on login" SecAutostart
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" \
    "${APPNAME}" '"$INSTDIR\omnidrive.exe"'
SectionEnd

Section "Uninstall"
  ; Stop it first: a running exe cannot be deleted.
  nsExec::ExecToStack 'taskkill /F /IM omnidrive.exe'
  Pop $0

  Delete "$INSTDIR\Uninstall.exe"
  RMDir /r "$INSTDIR"

  Delete "$SMPROGRAMS\${StartMenuDir}\${APPNAME}.lnk"
  Delete "$SMPROGRAMS\${StartMenuDir}\${APPNAME} CLI.lnk"
  RMDir "$SMPROGRAMS\${StartMenuDir}"
  Delete "$DESKTOP\${APPNAME}.lnk"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APPNAME}"

  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}"
  DeleteRegKey HKLM "Software\${APPNAME}"

  ; The user's data is deliberately left behind; deleting a storage app's state
  ; on uninstall would destroy the pools and sync jobs they configured.
  MessageBox MB_YESNO "Also delete your OmniDrive settings, pools and sync jobs?" \
    IDNO NoData
  RMDir /r "$APPDATA\OmniDrive"
NoData:
SectionEnd

Function .onInit
  !insertmacro MUI_LANGDLL_DISPLAY
  StrCpy $StartMenuDir "${APPNAME}"
FunctionEnd
