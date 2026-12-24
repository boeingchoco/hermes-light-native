; Per-user installer for Hermes Light Native. Built on Linux by build-windows.sh (makensis, no Wine).
; Defines from the build script: APP_EXE, OUT_FILE, VERSION, VERSION4, SIZE_KB, LICENSE_DIR
Unicode true
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!include "x64.nsh"
!include "WinVer.nsh"
!include "FileFunc.nsh"

!define APP_NAME "Hermes Light Native"
!define APP_ID "HermesLightNative"
!define EXE_NAME "hermes-light-native.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_ID}"

Name "${APP_NAME}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\${APP_ID}"
InstallDirRegKey HKCU "Software\${APP_ID}" "InstallDir"
RequestExecutionLevel user
ManifestDPIAware true
BrandingText "${APP_NAME} ${VERSION}"

VIProductVersion "${VERSION4}"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "FileDescription" "${APP_NAME} Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT License"

!define MUI_ICON "..\assets\icon.ico"
!define MUI_UNICON "..\assets\icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE_NAME}"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
; The first one is for a Windows in any other language.
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Korean"

LangString NeedWin10 ${LANG_KOREAN} "Windows 10 버전 1903 이상(64비트)이 필요합니다."
LangString NeedWin10 ${LANG_ENGLISH} "Windows 10 version 1903 or later (64-bit) is required."
LangString StillRunning ${LANG_KOREAN} "${APP_NAME}이 실행 중입니다. 앱을 종료한 뒤 다시 시도를 누르세요."
LangString StillRunning ${LANG_ENGLISH} "${APP_NAME} is running. Close it, then choose Retry."
LangString KeepData ${LANG_KOREAN} "저장된 연결과 설정도 지울까요?"
LangString KeepData ${LANG_ENGLISH} "Also delete saved connections and settings?"

; The exe is locked while it runs, so a failed open-for-append means it is still open.
!macro WaitForExit UN
Function ${UN}WaitForExit
  retry:
  IfFileExists "$INSTDIR\${EXE_NAME}" 0 free
  ClearErrors
  FileOpen $0 "$INSTDIR\${EXE_NAME}" a
  IfErrors busy
  FileClose $0
  Goto free
  busy:
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(StillRunning)" /SD IDCANCEL IDRETRY retry
  SetErrorLevel 2
  Quit
  free:
FunctionEnd
!macroend
!insertmacro WaitForExit ""
!insertmacro WaitForExit "un."

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
  ${OrIfNot} ${AtLeastBuild} 18362
    MessageBox MB_OK|MB_ICONSTOP "$(NeedWin10)" /SD IDOK
    SetErrorLevel 3
    Quit
  ${EndIf}
FunctionEnd

Section "Install"
  Call WaitForExit
  SetOutPath "$INSTDIR"
  File "/oname=${EXE_NAME}" "${APP_EXE}"
  File "..\assets\icon.ico"
  File "..\assets\icon.png"
  SetOutPath "$INSTDIR\licenses"
  File "${LICENSE_DIR}\*.*"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\${EXE_NAME}" "" "$INSTDIR\icon.ico"
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${EXE_NAME}" "" "$INSTDIR\icon.ico"
  ; The same identity as the running app, so a pinned shortcut and the open window share one taskbar button.
  WinShell::SetLnkAUMI "$SMPROGRAMS\${APP_NAME}.lnk" "${APP_ID}"
  WinShell::SetLnkAUMI "$DESKTOP\${APP_NAME}.lnk" "${APP_ID}"
  ; The picture in the head of its notifications. The app adds its name there.
  WriteRegStr HKCU "Software\Classes\AppUserModelId\${APP_ID}" "IconUri" "$INSTDIR\icon.png"
  WriteRegStr HKCU "Software\${APP_ID}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "Hermes Light Native contributors"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" ${SIZE_KB}
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Call un.WaitForExit
  Delete "$INSTDIR\${EXE_NAME}"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\icon.png"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /r "$INSTDIR\licenses"
  ; Windows keeps the folder that a program works in.
  SetOutPath "$TEMP"
  RMDir "$INSTDIR"
  WinShell::UninstShortcut "$SMPROGRAMS\${APP_NAME}.lnk"
  WinShell::UninstShortcut "$DESKTOP\${APP_NAME}.lnk"
  WinShell::UninstAppUserModelId "${APP_ID}"
  Delete "$SMPROGRAMS\${APP_NAME}.lnk"
  Delete "$DESKTOP\${APP_NAME}.lnk"
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\${APP_ID}"
  ; The name and the picture for its notifications.
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\${APP_ID}"
  ; Silent uninstall keeps user data.
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "$(KeepData)" /SD IDNO IDNO keep
  RMDir /r "$APPDATA\${APP_ID}"
  keep:
SectionEnd
