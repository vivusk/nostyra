; Nostyra's part of the installer: pages for the data folder and the ROM folder at the
; first setup, and a check that no game is running. The template (installer.nsi) includes
; this file before it defines ${PRODUCTNAME}, $PassiveMode and the others, so whatever
; uses them has to be inside a macro that the template inserts later.
;
; First setup: this user has neither chosen a data folder nor a library in the old place
; (%APPDATA%\Nostyra\data). Any other install asks nothing and writes nothing. Neither does
; an install into an unzipped portable copy: with portable.txt beside it, the app keeps
; its data in the install folder and never reads the two files below.
; The app reads data-location.txt (crates/ipc-protocol/src/data_root_location.rs) and
; installer-rom-folder.txt: one path each, UTF-8 without BOM.

!include "${__FILEDIR__}\nostyra-installer-helpers.nsh"

!define NOSTYRA_CONFIG_DIR "$APPDATA\Nostyra\config"
!define NOSTYRA_DATA_LOCATION_FILE "${NOSTYRA_CONFIG_DIR}\data-location.txt"
!define NOSTYRA_ROM_FOLDER_FILE "${NOSTYRA_CONFIG_DIR}\installer-rom-folder.txt"
!define NOSTYRA_OLD_LIBRARY_FILE "$APPDATA\Nostyra\data\nostyra.db"
; The app tests a data folder with a file of the same name.
!define NOSTYRA_WRITE_TEST_FILE ".nostyra-write-test"
; PORTABLE_MARKER_FILE of the app. Looked up each time: Back can change $INSTDIR.
!define NOSTYRA_PORTABLE_MARKER "$INSTDIR\portable.txt"

Var NostyraFirstSetup ; 1 or 0, empty until NostyraDetectFirstSetup ran
Var NostyraDataDir
Var NostyraRomDir
Var NostyraFolderBox
Var NostyraFolderNote

; Inserted by the template after the install directory page.
!macro NOSTYRA_SETUP_PAGES
  Page custom NostyraDataPageShow NostyraDataPageLeave
  Page custom NostyraRomPageShow NostyraRomPageLeave

  Function NostyraDetectFirstSetup
    ${If} $NostyraFirstSetup == ""
      Push $0
      SetShellVarContext current
      StrCpy $NostyraFirstSetup 1
      ${NostyraFileHasText} "${NOSTYRA_DATA_LOCATION_FILE}" $0
      ${If} $0 = 1
      ${OrIf} ${FileExists} "${NOSTYRA_OLD_LIBRARY_FILE}"
        StrCpy $NostyraFirstSetup 0
      ${EndIf}
      Pop $0
    ${EndIf}
  FunctionEnd

  ; Leaves the calling page function when there is nothing to ask.
  Function NostyraSkipPageUnlessFirstSetup
    Call NostyraDetectFirstSetup
    ${If} $PassiveMode = 1
    ${OrIf} $NostyraFirstSetup <> 1
    ${OrIf} ${FileExists} "${NOSTYRA_PORTABLE_MARKER}"
      Abort
    ${EndIf}
  FunctionEnd

  Function NostyraDataPageShow
    Call NostyraSkipPageUnlessFirstSetup
    ${If} $NostyraDataDir == ""
      ${NostyraDefaultDataDir} $NostyraDataDir
    ${EndIf}

    !insertmacro MUI_HEADER_TEXT "Choose Data Folder" "Choose where Nostyra keeps your library and saves."
    nsDialogs::Create 1018
    Pop $0
    ${If} $0 == error
      Abort
    ${EndIf}
    ${NSD_CreateLabel} 0 0 100% 34u "Nostyra keeps your game library, saves, save states, settings and downloaded emulator cores in this folder. Updates keep it, and uninstalling Nostyra does not delete it."
    Pop $0
    ${NSD_CreateDirRequest} 0 40u 77% 13u ""
    Pop $NostyraFolderBox
    ${NSD_CreateBrowseButton} 79% 39u 21% 15u "B&rowse..."
    Pop $0
    ${NSD_OnClick} $0 NostyraDataBrowse
    ${NSD_CreateLabel} 0 62u 100% 50u ""
    Pop $NostyraFolderNote
    ${NSD_OnChange} $NostyraFolderBox NostyraDataDirChanged
    ${NSD_SetText} $NostyraFolderBox $NostyraDataDir
    Call NostyraUpdateDataNote
    nsDialogs::Show
  FunctionEnd

  Function NostyraDataBrowse
    Pop $0
    nsDialogs::SelectFolderDialog "Select the folder for Nostyra's data" "$NostyraDataDir"
    Pop $0
    ${If} $0 != error
      ${NSD_SetText} $NostyraFolderBox $0
    ${EndIf}
  FunctionEnd

  ; Kept on every change: Back does not call the leave function.
  Function NostyraDataDirChanged
    Pop $0
    ${NSD_GetText} $NostyraFolderBox $NostyraDataDir
    Call NostyraUpdateDataNote
  FunctionEnd

  Function NostyraUpdateDataNote
    ; Looks on disk only for X:\...: each half-typed server name of \\server\share would
    ; block the window for seconds. The leave function checks the final path in any case.
    StrCpy $0 "plain"
    StrCpy $1 $NostyraDataDir 1 1
    ${If} $1 == ":"
      ${NostyraClassifyDataDir} "$NostyraDataDir" $0
    ${EndIf}
    StrCpy $1 ""
    ${If} $0 == "cloud"
      StrCpy $1 "Warning: this folder holds $\"nostyra-cloud$\", so it is used to sync cloud saves. The data folder should be a different one: a library inside a synced folder can be damaged."
    ${ElseIf} $0 == "library"
      StrCpy $1 "This folder already holds a Nostyra library. Nostyra will go on using it."
    ${ElseIf} $0 == "onedrive"
      StrCpy $1 "This folder is synced by OneDrive, which can damage the library while Nostyra uses it. A folder outside OneDrive is safer. To share saves between devices, use Cloud saves in Nostyra's settings."
    ${ElseIf} $DOCUMENTS != ""
      ; Say why the default is not in Documents, as the user guide does.
      ${NostyraIsInOneDrive} "$DOCUMENTS" $0
      ${If} $0 = 1
      ${AndIf} $NostyraDataDir == "$PROFILE\Nostyra"
        StrCpy $1 "Your Documents folder is synced by OneDrive, so Nostyra suggests a folder outside it."
      ${EndIf}
    ${EndIf}
    ${NSD_SetText} $NostyraFolderNote $1
  FunctionEnd

  Function NostyraDataPageLeave
    ${NSD_GetText} $NostyraFolderBox $0
    ${NostyraNormalizePath} "$0" $0
    ${If} $0 == ""
      MessageBox MB_OK|MB_ICONEXCLAMATION "Enter the full path of a folder, for example D:\Nostyra."
      Abort
    ${EndIf}
    ${NostyraIsUnderFolder} "$0" "$INSTDIR" $1
    ${If} $1 = 1
      MessageBox MB_OK|MB_ICONEXCLAMATION "The data folder cannot be inside the folder that Nostyra is installed in:$\r$\n$INSTDIR$\r$\n$\r$\nChoose another folder."
      Abort
    ${EndIf}
    ${NostyraClassifyDataDir} "$0" $1
    ${If} $1 == "cloud"
      MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "This folder is used to sync cloud saves:$\r$\n$0$\r$\n$\r$\nA library inside a synced folder can be damaged. Use it as the data folder anyway?" IDYES +2
      Abort
    ${EndIf}

    ; Creates the folder only to test it: Cancel must not leave an empty one behind.
    StrCpy $2 0
    ${IfNot} ${FileExists} "$0\*.*"
      StrCpy $2 1
    ${EndIf}
    ClearErrors
    CreateDirectory "$0"
    FileOpen $1 "$0\${NOSTYRA_WRITE_TEST_FILE}" w
    ${If} ${Errors}
      MessageBox MB_OK|MB_ICONEXCLAMATION "Nostyra cannot write to this folder:$\r$\n$0$\r$\n$\r$\nChoose another folder."
      Abort
    ${EndIf}
    FileClose $1
    Delete "$0\${NOSTYRA_WRITE_TEST_FILE}"
    ${If} $2 = 1
      RMDir "$0"
    ${EndIf}
    StrCpy $NostyraDataDir $0
  FunctionEnd

  Function NostyraRomPageShow
    Call NostyraSkipPageUnlessFirstSetup
    ; A library that is already there has its own ROM folders.
    ${NostyraClassifyDataDir} "$NostyraDataDir" $0
    ${If} $0 == "library"
    ${OrIf} ${FileExists} "$NostyraDataDir\nostyra.db"
      StrCpy $NostyraRomDir ""
      Abort
    ${EndIf}

    !insertmacro MUI_HEADER_TEXT "Choose ROM Folder" "Choose the folder that holds your games (optional)."
    nsDialogs::Create 1018
    Pop $0
    ${If} $0 == error
      Abort
    ${EndIf}
    ${NSD_CreateLabel} 0 0 100% 34u "Nostyra scans this folder and its subfolders for games. Use ROMs you own."
    Pop $0
    ${NSD_CreateDirRequest} 0 40u 77% 13u "$NostyraRomDir"
    Pop $NostyraFolderBox
    ${NSD_CreateBrowseButton} 79% 39u 21% 15u "B&rowse..."
    Pop $0
    ${NSD_OnClick} $0 NostyraRomBrowse
    ${NSD_CreateLabel} 0 62u 100% 20u "Leave empty to choose later in Nostyra."
    Pop $0
    ${NSD_OnChange} $NostyraFolderBox NostyraRomDirChanged
    nsDialogs::Show
  FunctionEnd

  Function NostyraRomBrowse
    Pop $0
    nsDialogs::SelectFolderDialog "Select the folder that holds your games" "$NostyraRomDir"
    Pop $0
    ${If} $0 != error
      ${NSD_SetText} $NostyraFolderBox $0
    ${EndIf}
  FunctionEnd

  Function NostyraRomDirChanged
    Pop $0
    ${NSD_GetText} $NostyraFolderBox $NostyraRomDir
  FunctionEnd

  Function NostyraRomPageLeave
    ${NSD_GetText} $NostyraFolderBox $NostyraRomDir
    ${If} $NostyraRomDir == ""
      Return
    ${EndIf}
    ${NostyraNormalizePath} "$NostyraRomDir" $0
    ${If} $0 == ""
    ${OrIfNot} ${FileExists} "$0\*.*"
      MessageBox MB_OK|MB_ICONEXCLAMATION "This folder does not exist. Choose the folder that holds your games, or leave the box empty."
      Abort
    ${EndIf}
    ${If} $0 == $NostyraDataDir
      MessageBox MB_OK|MB_ICONEXCLAMATION "This is the data folder. Choose the folder that holds your games, or leave the box empty."
      Abort
    ${EndIf}
    StrCpy $NostyraRomDir $0
  FunctionEnd

  ; Writes the choices of the first setup. A failure does not fail the install: the app
  ; falls back to its default folder and asks again.
  Function NostyraSaveFirstSetup
    Call NostyraDetectFirstSetup
    ${If} $NostyraFirstSetup <> 1
    ${OrIf} ${FileExists} "${NOSTYRA_PORTABLE_MARKER}"
      Return
    ${EndIf}
    Push $0
    ${If} $NostyraDataDir == "" ; silent and passive installs show no page
      ${NostyraDefaultDataDir} $NostyraDataDir
    ${EndIf}

    StrCpy $0 0
    CreateDirectory "$NostyraDataDir"
    ${If} ${FileExists} "$NostyraDataDir\*.*"
      ${NostyraWriteUtf8File} "${NOSTYRA_DATA_LOCATION_FILE}" "$NostyraDataDir" $0
    ${EndIf}
    ${If} $0 = 1
      DetailPrint "Data folder: $NostyraDataDir"
    ${Else}
      DetailPrint "The data folder could not be set: $NostyraDataDir"
      ${IfNot} ${Silent}
      ${AndIf} $PassiveMode <> 1
        MessageBox MB_OK|MB_ICONEXCLAMATION "The data folder could not be set. Nostyra will ask for it when you start it."
      ${EndIf}
    ${EndIf}

    ${If} $NostyraRomDir == ""
      Delete "${NOSTYRA_ROM_FOLDER_FILE}"
    ${Else}
      ${NostyraWriteUtf8File} "${NOSTYRA_ROM_FOLDER_FILE}" "$NostyraRomDir" $0
      ${If} $0 = 1
        DetailPrint "ROM folder: $NostyraRomDir"
      ${Else}
        DetailPrint "The ROM folder could not be set: $NostyraRomDir"
        ${IfNot} ${Silent}
        ${AndIf} $PassiveMode <> 1
          MessageBox MB_OK|MB_ICONEXCLAMATION "The ROM folder could not be set. Nostyra will ask for it when you start it."
        ${EndIf}
      ${EndIf}
    ${EndIf}
    Pop $0
  FunctionEnd
!macroend

; A running game may have unsaved progress, so it is never closed from here. Windows
; refuses to open a running program for writing. Abort ends with an exit code other than 0.
!macro NostyraCheckGameNotRunning
  Push $0
  ${DoWhile} ${FileExists} "$INSTDIR\nostyra-runner.exe"
    ClearErrors
    FileOpen $0 "$INSTDIR\nostyra-runner.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      ${ExitDo}
    ${EndIf}
    ${If} ${Silent}
    ${OrIf} $PassiveMode = 1
      Abort "A game is still running in Nostyra. Close it and try again."
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "A game is still running in Nostyra. Save and close the game, then click Retry." IDRETRY +2
    Abort "A game is still running in Nostyra. Close it and try again."
  ${Loop}
  Pop $0
!macroend

; An install over an older version (silent, or "Do not uninstall") does not remove files that
; the new one no longer has, and the new uninstaller does not know them. The old uninstaller
; does: it removes exactly what its version packed. /UPDATE keeps shortcuts and autostart,
; _?= makes ExecWait wait for it. Only when the registry says that uninstall.exe is ours:
; $INSTDIR can be a folder of another program.
!macro NostyraRemoveOldVersion
  ReadRegStr $0 SHCTX "${UNINSTKEY}" "InstallLocation"
  ${If} $0 == "$\"$INSTDIR$\""
  ${AndIf} ${FileExists} "$INSTDIR\uninstall.exe"
    ExecWait '"$INSTDIR\uninstall.exe" /S /UPDATE _?=$INSTDIR'
  ${EndIf}
  ; The launcher would still find an old emulator core, whoever put it there.
  Delete "$INSTDIR\nostyra_*_libretro.dll"
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro NostyraCheckGameNotRunning
  ; The template's own check, before anything is removed: Cancel there must leave the
  ; installed version whole.
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !insertmacro NostyraRemoveOldVersion
!macroend

!macro NSIS_HOOK_POSTINSTALL
  Call NostyraSaveFirstSetup
!macroend

; Also reached when the installer of a new version removes the old one first.
!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro NostyraCheckGameNotRunning
!macroend
