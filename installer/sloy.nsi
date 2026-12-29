; Sloy installer (NSIS 3). Build: makensis -DEXE=path\to\Sloy.exe sloy.nsi
; Installs for the current user, so no administrator rights are needed.
Unicode true
!ifndef EXE
  !define EXE "..\target\release\Sloy.exe"
!endif
!define VERSION "1.1.0"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Sloy"

!include MUI2.nsh
!include nsDialogs.nsh
!include LogicLib.nsh
!include FileFunc.nsh
!include x64.nsh

Name "Sloy"
BrandingText "Sloy ${VERSION}"
OutFile "Sloy-Setup.exe"
RequestExecutionLevel user
SetCompressor /SOLID lzma
InstallDir "$LOCALAPPDATA\Programs\Sloy"
InstallDirRegKey HKCU "Software\Sloy" "Dir"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Sloy"
VIAddVersionKey "FileDescription" "Sloy Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "-"

Var Lang        ; en or ru
Var RadioEn
Var RadioRu

!define MUI_ICON "..\assets\icon.ico"
!define MUI_UNICON "..\assets\icon.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "side.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "side.bmp"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "Sloy is an offline music player. Every music folder you choose becomes a playlist.$\r$\n$\r$\nSetup will ask where to install the player and which language it should use.$\r$\n$\r$\nClick Next to continue."
!define MUI_DIRECTORYPAGE_TEXT_TOP "Setup will install Sloy in the folder below. To use a different folder, click Browse. Playlists and settings are stored in the same folder, so it must be writable."
!define MUI_FINISHPAGE_RUN "$INSTDIR\Sloy.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Start Sloy"
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Create a desktop shortcut"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION DesktopShortcut

!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckFolder
!insertmacro MUI_PAGE_DIRECTORY
Page custom LangPage LangLeave
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Sloy needs 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
  ; silent install: Sloy-Setup.exe /S /LANGUAGE=ru /D=C:\Folder
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/LANGUAGE=" $Lang
  ${If} $Lang != "ru"
  ${AndIf} $Lang != "en"
    StrCpy $Lang ""
  ${EndIf}
FunctionEnd

; Can we write there? Program Files would fail without administrator rights.
Function CheckFolder
  StrCpy $1 0
  ${IfNot} ${FileExists} "$INSTDIR\*.*"
    StrCpy $1 1
  ${EndIf}
  ClearErrors
  CreateDirectory "$INSTDIR"
  FileOpen $0 "$INSTDIR\sloy-test.tmp" w
  ${If} ${Errors}
    MessageBox MB_ICONEXCLAMATION "Windows does not allow writing to this folder:$\r$\n$INSTDIR$\r$\n$\r$\nPlease choose another one. Folders such as Program Files need administrator rights and do not suit Sloy, because it keeps playlists next to the program."
    Abort
  ${EndIf}
  FileClose $0
  Delete "$INSTDIR\sloy-test.tmp"
  ${If} $1 = 1
    RMDir "$INSTDIR"
  ${EndIf}
FunctionEnd

; Keeps the language of a previous installation when there is one.
Function DefaultLang
  ${If} $Lang == ""
    StrCpy $Lang "en"
    ClearErrors
    FileOpen $0 "$INSTDIR\language.txt" r
    ${IfNot} ${Errors}
      FileRead $0 $1
      FileClose $0
      StrCpy $1 $1 2
      ${If} $1 == "ru"
        StrCpy $Lang "ru"
      ${EndIf}
    ${EndIf}
  ${EndIf}
FunctionEnd

Function LangPage
  Call DefaultLang
  !insertmacro MUI_HEADER_TEXT "Choose Language" "Choose the language of the player."
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateLabel} 0 0 100% 24u "Sloy will be installed in the selected language. You can change it later inside the player."
  Pop $0
  ${NSD_CreateFirstRadioButton} 10u 34u 100% 14u "English"
  Pop $RadioEn
  ${NSD_CreateAdditionalRadioButton} 10u 52u 100% 14u "Russian (Русский)"
  Pop $RadioRu
  ${If} $Lang == "ru"
    ${NSD_Check} $RadioRu
    ${NSD_SetFocus} $RadioRu
  ${Else}
    ${NSD_Check} $RadioEn
    ${NSD_SetFocus} $RadioEn
  ${EndIf}
  nsDialogs::Show
FunctionEnd

Function LangLeave
  ${NSD_GetState} $RadioRu $0
  ${If} $0 = ${BST_CHECKED}
    StrCpy $Lang "ru"
  ${Else}
    StrCpy $Lang "en"
  ${EndIf}
FunctionEnd

; A running program can't be opened for writing.
!macro WaitClosed
  ${Do}
    ${IfNot} ${FileExists} "$INSTDIR\Sloy.exe"
      ${ExitDo}
    ${EndIf}
    ClearErrors
    FileOpen $0 "$INSTDIR\Sloy.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      ${ExitDo}
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Sloy is running. Close it and click Retry." /SD IDCANCEL IDRETRY +2
    Abort "Sloy is running."
  ${Loop}
!macroend

Section
  Call DefaultLang
  !insertmacro WaitClosed
  SetOutPath "$INSTDIR"
  File "/oname=Sloy.exe" "${EXE}"
  File "/oname=Font license.txt" "..\assets\OFL.txt"
  ${If} $Lang == "ru"
    File "/oname=README.txt" "README.ru.txt"
  ${Else}
    File "/oname=README.txt" "README.en.txt"
  ${EndIf}
  FileOpen $0 "$INSTDIR\language.txt" w
  FileWrite $0 "$Lang"
  FileClose $0

  CreateShortcut "$SMPROGRAMS\Sloy.lnk" "$INSTDIR\Sloy.exe"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Sloy" "Dir" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Sloy"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\Sloy.exe"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/M=Sloy.exe /S=0K /G=0" $0 $1 $2
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" $0
SectionEnd

Function DesktopShortcut
  CreateShortcut "$DESKTOP\Sloy.lnk" "$INSTDIR\Sloy.exe"
FunctionEnd

; Removes only what Setup and the player created. Other files in the folder stay.
Section Uninstall
  !insertmacro WaitClosed
  Delete "$INSTDIR\Sloy.exe"
  Delete "$INSTDIR\README.txt"
  Delete "$INSTDIR\Font license.txt"
  Delete "$INSTDIR\language.txt"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$SMPROGRAMS\Sloy.lnk"
  Delete "$DESKTOP\Sloy.lnk"
  ${If} ${FileExists} "$INSTDIR\Data\*.*"
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also delete your playlists, covers and settings?$\r$\n$\r$\nYour music files are not affected either way." /SD IDNO IDNO keep
    RMDir /r "$INSTDIR\Data"
    keep:
  ${EndIf}
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${KEY}"
  DeleteRegKey HKCU "Software\Sloy"
SectionEnd
