; Installateur de ScreenApp (NSIS, par utilisateur : aucun droit administrateur requis)
Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!define APP "ScreenApp"
!ifndef VERSION
  !define VERSION "1.0.0"
!endif
!define EXE "ScreenApp.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\ScreenApp"

Name "${APP}"
OutFile "..\dist\ScreenApp-Setup-${VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
InstallDirRegKey HKCU "Software\${APP}" "InstallDir"
BrandingText "${APP} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "FileDescription" "Installation de ${APP}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "ScreenApp"

!include "MUI2.nsh"
!define MUI_ICON "..\res\screenapp.ico"
!define MUI_UNICON "..\res\screenapp.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "welcome.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "welcome.bmp"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "header.bmp"
!define MUI_ABORTWARNING

!define MUI_WELCOMEPAGE_TITLE "Installer ${APP}"
!define MUI_WELCOMEPAGE_TEXT "ScreenApp est un outil de capture d'écran ultra léger : capture de zone ou d'écran entier, dessin avant validation, envoi en ligne.$\r$\n$\r$\nL'installation prend quelques secondes et ne demande pas de droits administrateur."
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Lancer ScreenApp"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "French"

; Ferme une version déjà lancée (nouvelle ou ancienne) avant de copier les fichiers.
!macro CloseApp
  ; ScreenApp peut tourner en administrateur (taskkill sans droits échouerait) : on lui demande
  ; d'abord de se fermer elle-même (WM_COMMAND, CMD_QUIT = 14).
  FindWindow $0 "ScreenAppMain"
  IntCmp $0 0 +3
    SendMessage $0 0x0111 14 0 /TIMEOUT=3000
    Sleep 600
  nsExec::Exec 'taskkill /IM ScreenApp.exe /F'
  nsExec::Exec 'taskkill /IM capt.exe /F'
  Sleep 400
!macroend

Section "ScreenApp (obligatoire)" SecMain
  SectionIn RO
  !insertmacro CloseApp
  SetOutPath "$INSTDIR"
  File "..\target\x86_64-pc-windows-gnu\release\${EXE}"
  WriteUninstaller "$INSTDIR\Desinstaller.exe"

  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}" 0

  WriteRegStr HKCU "Software\${APP}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "ScreenApp"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Desinstaller.exe"'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" 600

  ; Nouvelle icône : on recrée le raccourci du Bureau s'il existe et on vide le cache d'icônes
  ; de Windows, sinon la barre des tâches et l'Explorateur gardent l'ancienne.
  IfFileExists "$DESKTOP\${APP}.lnk" 0 +2
    CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}" 0
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  nsExec::Exec '"$SYSDIR\ie4uinit.exe" -show'
SectionEnd

Section "Raccourci sur le Bureau" SecDesktop
  CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\${EXE}" 0
SectionEnd

Section "Lancer au démarrage de Windows" SecStartup
  ; Déjà réglé en administrateur (tâche planifiée) : la clé Run ferait un double lancement.
  nsExec::Exec 'schtasks /Query /TN "${APP}"'
  Pop $0
  StrCmp $0 "0" startup_done
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP}" '"$INSTDIR\${EXE}" --tray'
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Capt"
  startup_done:
SectionEnd

LangString DESC_MAIN ${LANG_FRENCH} "L'application elle-même (environ 500 Ko)."
LangString DESC_DESKTOP ${LANG_FRENCH} "Ajoute une icône ScreenApp sur le Bureau."
LangString DESC_STARTUP ${LANG_FRENCH} "ScreenApp démarre en silence avec Windows, en administrateur pour que ses raccourcis marchent aussi dans les jeux et les applis admin (Windows le demande une seule fois)."
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} $(DESC_MAIN)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} $(DESC_DESKTOP)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStartup} $(DESC_STARTUP)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; Mise à jour silencieuse depuis l'app : on ne recrée pas les raccourcis optionnels.
Function .onInit
  IfSilent 0 +3
    SectionSetFlags ${SecDesktop} 0
    SectionSetFlags ${SecStartup} 0
FunctionEnd

Function .onInstSuccess
  IfSilent 0 +2
    Exec '"$INSTDIR\${EXE}"'
FunctionEnd

Section "Uninstall"
  !insertmacro CloseApp
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\Desinstaller.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}.lnk"
  Delete "$DESKTOP\${APP}.lnk"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP}"
  ; Tâche de démarrage en administrateur : la retirer peut demander l'accord de Windows.
  nsExec::Exec 'schtasks /Query /TN "${APP}"'
  Pop $0
  StrCmp $0 "0" 0 task_done
    nsExec::Exec 'schtasks /Delete /TN "${APP}" /F'
    Pop $0
    StrCmp $0 "0" task_done
    IfSilent task_done
    ExecShellWait "runas" "$SYSDIR\schtasks.exe" '/Delete /TN "${APP}" /F' SW_HIDE
  task_done:
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\Classes\*\shell\${APP}"
  DeleteRegKey HKCU "Software\${APP}"
  ; Les réglages (%APPDATA%\ScreenApp) et les captures sont conservés.
SectionEnd
