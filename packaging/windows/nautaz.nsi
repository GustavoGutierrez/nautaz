; Nautaz Browser Windows installer (spec 028): NSIS 3 and Modern UI 2.
;
; Built by packaging/windows/build.sh, which stages the files and writes the explicit
; install/uninstall lists:
;
;   makensis -NOCD -DAPP_VERSION=0.2.0 -DAPP_NUMBERS=0.2.0.0 -DOUT_FILE=<setup.exe> \
;            -DLISTS=<dir with install.nsh/uninstall.nsh> -DICON=<nautaz.ico> \
;            packaging/windows/nautaz.nsi
;
; Per-user install: no administrator, $LOCALAPPDATA\Programs\Nautaz, HKCU keys only.
; Not signed (spec 034). The browser engine still reports UNSUPPORTED_PLATFORM on Windows.

Unicode true

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"

!ifndef APP_VERSION
  !error "Define APP_VERSION"
!endif
!ifndef APP_NUMBERS
  !error "Define APP_NUMBERS (four numbers)"
!endif
!ifndef OUT_FILE
  !error "Define OUT_FILE"
!endif
!ifndef LISTS
  !error "Define LISTS"
!endif
!ifndef ICON
  !error "Define ICON"
!endif
; NSIS on Windows does not find files with forward slashes: SEP is "\" there.
!ifndef SEP
  !define SEP "/"
!endif

!define LANG_ENGLISH 1033
!define LANG_SPANISH 1034

!define APP "Nautaz Browser"
!define EXE "nautaz.exe"
!define PUBLISHER "Nautaz"
!define KEY "Software\Nautaz"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Nautaz"

Name "${APP} ${APP_VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\Nautaz"
InstallDirRegKey HKCU "${KEY}" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "${APP} ${APP_VERSION}"
ManifestDPIAware true

VIProductVersion "${APP_NUMBERS}"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "CompanyName" "${PUBLISHER}"
VIAddVersionKey "FileDescription" "${APP} Setup"
VIAddVersionKey "FileVersion" "${APP_VERSION}"
VIAddVersionKey "ProductVersion" "${APP_VERSION}"
VIAddVersionKey "LegalCopyright" "Copyright (c) 2026 Ing. Gustavo Gutierrez. All rights reserved."

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_LANGDLL_REGISTRY_ROOT "HKCU"
!define MUI_LANGDLL_REGISTRY_KEY "${KEY}"
!define MUI_LANGDLL_REGISTRY_VALUENAME "Language"
!define MUI_WELCOMEPAGE_TEXT "$(WELCOME_TEXT)"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "Spanish"
!insertmacro MUI_LANGUAGE "English"

LangString WELCOME_TEXT ${LANG_SPANISH} "Este asistente instalará ${APP} ${APP_VERSION} solo para tu usuario (sin permisos de administrador).$\r$\n$\r$\nVersión preliminar sin firmar: el motor del navegador todavía no está habilitado en Windows y responde «plataforma no soportada». Los clientes nautaz-cli (cli, mcp, gherkin, update) sí funcionan."
LangString WELCOME_TEXT ${LANG_ENGLISH} "This wizard will install ${APP} ${APP_VERSION} for your user only (no administrator rights).$\r$\n$\r$\nUnsigned preview: the browser engine is not enabled on Windows yet and reports an unsupported platform. The nautaz-cli clients (cli, mcp, gherkin, update) do work."
LangString UNINST_LINK ${LANG_SPANISH} "Desinstalar Nautaz Browser"
LangString UNINST_LINK ${LANG_ENGLISH} "Uninstall Nautaz Browser"
LangString X64_ONLY ${LANG_SPANISH} "Nautaz Browser requiere Windows de 64 bits (x64)."
LangString X64_ONLY ${LANG_ENGLISH} "Nautaz Browser requires 64-bit Windows (x64)."

Function .onInit
  SetShellVarContext current
  !insertmacro MUI_LANGDLL_DISPLAY
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "$(X64_ONLY)" /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Function un.onInit
  SetShellVarContext current
  !insertmacro MUI_UNGETLANGUAGE
FunctionEnd

Section "Nautaz Browser"
  SectionIn RO
  SetShellVarContext current

!include "${LISTS}${SEP}install.nsh"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateDirectory "$SMPROGRAMS\Nautaz"
  CreateShortcut "$SMPROGRAMS\Nautaz\Nautaz Browser.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}" 0
  CreateShortcut "$SMPROGRAMS\Nautaz\$(UNINST_LINK).lnk" "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "${KEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  SectionGetSize 0 $0
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" "$0"
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetShellVarContext current

  Delete "$SMPROGRAMS\Nautaz\Nautaz Browser.lnk"
  ; In the language it was installed in, or the other one.
  Delete "$SMPROGRAMS\Nautaz\Desinstalar Nautaz Browser.lnk"
  Delete "$SMPROGRAMS\Nautaz\Uninstall Nautaz Browser.lnk"
  RMDir "$SMPROGRAMS\Nautaz"

  ; What was installed, and no more: profiles, artifacts and settings stay.
!include "${LISTS}${SEP}uninstall.nsh"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
