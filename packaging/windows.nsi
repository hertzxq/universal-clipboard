Unicode true
RequestExecutionLevel user
ManifestDPIAware true
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!include "x64.nsh"
!include "Sections.nsh"
!define APPKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Perekin"
!define STARTUP "Software\Microsoft\Windows\CurrentVersion\Run"
Name "Перекинь"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\Perekin"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Перекинь"
VIAddVersionKey "FileDescription" "Перекинь — установка для Windows"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "hertzxq"
ShowInstDetails nevershow
!define MUI_ICON "..\assets\perekin.ico"
!define MUI_UNICON "..\assets\perekin.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TITLE "Перекинь ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "Общий буфер для Windows и Mac.$\r$\n$\r$\nПрограмма установится только для вашей учётной записи. Закройте запущенную версию перед установкой.$\r$\n$\r$\nВаша история и связь с Mac сохранятся."
!define MUI_COMPONENTSPAGE_SMALLDESC
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\perekin.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Запустить Перекинь"
!insertmacro MUI_PAGE_FINISH
!define MUI_UNCONFIRMPAGE_TEXT_TOP "Программа и её ярлыки будут удалены. История и код подключения останутся в папке профиля."
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"

Section "Программа и ярлык в меню «Пуск»" Main
  SectionIn RO
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File /oname=perekin.exe "${BINARY}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Перекинь.lnk" "$INSTDIR\perekin.exe"
  WriteRegStr HKCU "${APPKEY}" "DisplayName" "Перекинь"
  WriteRegStr HKCU "${APPKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${APPKEY}" "Publisher" "hertzxq"
  WriteRegStr HKCU "${APPKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${APPKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${APPKEY}" "DisplayIcon" "$INSTDIR\perekin.exe"
  WriteRegDWORD HKCU "${APPKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${APPKEY}" "NoRepair" 1
SectionEnd
Section /o "Ярлык на рабочем столе" Desktop
  CreateShortcut "$DESKTOP\Перекинь.lnk" "$INSTDIR\perekin.exe"
SectionEnd
Section /o "Запуск при входе в Windows" Login
  WriteRegStr HKCU "${STARTUP}" "Perekin" '"$INSTDIR\perekin.exe" --autostart'
SectionEnd
Section -Preferences
  ${If} $R0 == "existing"
  ${IfNot} ${SectionIsSelected} ${Desktop}
    Delete "$DESKTOP\Перекинь.lnk"
  ${EndIf}
  ${IfNot} ${SectionIsSelected} ${Login}
    DeleteRegValue HKCU "${STARTUP}" "Perekin"
  ${EndIf}
  ${EndIf}
SectionEnd

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Нужна 64-разрядная Windows."
    Abort
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\Uninstall.exe"
    StrCpy $R0 "existing"
  ${EndIf}
  ${If} ${FileExists} "$DESKTOP\Перекинь.lnk"
    !insertmacro SelectSection ${Desktop}
  ${EndIf}
  ReadRegStr $0 HKCU "${STARTUP}" "Perekin"
  ${If} $0 != ""
    !insertmacro SelectSection ${Login}
  ${EndIf}
FunctionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${Main} "Установка в $INSTDIR без прав администратора."
  !insertmacro MUI_DESCRIPTION_TEXT ${Desktop} "Добавить ярлык для быстрого запуска."
  !insertmacro MUI_DESCRIPTION_TEXT ${Login} "При входе программа откроется и начнёт синхронизацию с Mac."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  SetShellVarContext current
  ClearErrors
  Delete "$INSTDIR\perekin.exe"
  IfErrors 0 +3
    MessageBox MB_ICONSTOP "Закройте Перекинь и повторите удаление."
    Abort
  Delete "$SMPROGRAMS\Перекинь.lnk"
  Delete "$DESKTOP\Перекинь.lnk"
  DeleteRegValue HKCU "${STARTUP}" "Perekin"
  DeleteRegKey HKCU "${APPKEY}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
