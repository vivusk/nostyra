; Path and file helpers of Nostyra's installer. They use no variable or define of the
; installer template, so helpers-test.nsi can run them on their own
; (scripts/test-windows-installer-helpers.ps1).
;
; Each ${Nostyra...} call takes its arguments and then the variable for the result. All
; other registers keep their values.

!ifndef NOSTYRA_INSTALLER_HELPERS
!define NOSTYRA_INSTALLER_HELPERS

!include LogicLib.nsh
!include FileFunc.nsh

!define NOSTYRA_CP_UTF8 65001
!define NOSTYRA_MOVEFILE_REPLACE_EXISTING 1

!macro _NostyraCall1 function a result
  Push "${a}"
  Call ${function}
  Pop ${result}
!macroend
!macro _NostyraCall2 function a b result
  Push "${a}"
  Push "${b}"
  Call ${function}
  Pop ${result}
!macroend

!define NostyraWriteUtf8File '!insertmacro _NostyraCall2 NostyraWriteUtf8File'
!define NostyraFileHasText '!insertmacro _NostyraCall1 NostyraFileHasText'
!define NostyraNormalizePath '!insertmacro _NostyraCall1 NostyraNormalizePath'
!define NostyraIsUnderFolder '!insertmacro _NostyraCall2 NostyraIsUnderFolder'
!define NostyraIsInOneDrive '!insertmacro _NostyraCall1 NostyraIsInOneDrive'
!define NostyraChooseDefaultDataDir '!insertmacro _NostyraCall2 NostyraChooseDefaultDataDir'
!define NostyraDefaultDataDir '!insertmacro _NostyraCall2 NostyraChooseDefaultDataDir "$DOCUMENTS" "$PROFILE"'
!define NostyraClassifyDataDir '!insertmacro _NostyraCall1 NostyraClassifyDataDir'

; ${NostyraWriteUtf8File} <file> <text> <result>: 1 when <file> holds exactly <text> as
; UTF-8, without BOM, line end or NUL. FileWrite would write ANSI and lose letters.
; Written beside the file first, so that <file> is never half-written.
Function NostyraWriteUtf8File
  Exch $0 ; text
  Exch
  Exch $1 ; file
  Push $2 ; bytes, with the closing NUL
  Push $3 ; buffer
  Push $4 ; file handle
  Push $5 ; bytes written
  Push $6 ; result

  StrCpy $6 0
  ${GetParent} "$1" $2
  CreateDirectory "$2"
  System::Call 'kernel32::WideCharToMultiByte(i ${NOSTYRA_CP_UTF8}, i 0, w r0, i -1, p 0, i 0, p 0, p 0) i .r2'
  ${If} $2 > 0
    System::Alloc $2
    Pop $3
    ${If} $3 P<> 0
      System::Call 'kernel32::WideCharToMultiByte(i ${NOSTYRA_CP_UTF8}, i 0, w r0, i -1, p r3, i r2, p 0, p 0) i .r2'
      IntOp $2 $2 - 1
      ClearErrors
      FileOpen $4 "$1.tmp" w
      ${IfNot} ${Errors}
        System::Call 'kernel32::WriteFile(p r4, p r3, i r2, *i .r5, p 0) i .r6'
        FileClose $4
        ${If} $6 <> 0
        ${AndIf} $5 = $2
          System::Call 'kernel32::MoveFileExW(w "$1.tmp", w r1, i ${NOSTYRA_MOVEFILE_REPLACE_EXISTING}) i .r6'
        ${Else}
          StrCpy $6 0
        ${EndIf}
        ${If} $6 = 0
          Delete "$1.tmp"
        ${Else}
          StrCpy $6 1
        ${EndIf}
      ${EndIf}
      System::Free $3
    ${EndIf}
  ${EndIf}

  StrCpy $0 $6
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Exch $0
FunctionEnd

; ${NostyraFileHasText} <file> <result>: 1 when the file holds more than white space. A
; file that exists but cannot be read counts as text: nobody may overwrite it unseen.
Function NostyraFileHasText
  Exch $0 ; file, then the result
  Push $1 ; file handle
  Push $2 ; byte

  ${If} ${FileExists} "$0"
    ClearErrors
    FileOpen $1 "$0" r
    ${If} ${Errors}
      StrCpy $0 1
    ${Else}
      StrCpy $0 0
      ${Do}
        ClearErrors
        FileReadByte $1 $2
        ${If} ${Errors}
          ${ExitDo}
        ${EndIf}
        ${If} $2 <> 9
        ${AndIf} $2 <> 10
        ${AndIf} $2 <> 13
        ${AndIf} $2 <> 32
          StrCpy $0 1
          ${ExitDo}
        ${EndIf}
      ${Loop}
      FileClose $1
    ${EndIf}
  ${Else}
    StrCpy $0 0
  ${EndIf}

  Pop $2
  Pop $1
  Exch $0
FunctionEnd

; ${NostyraNormalizePath} <path> <result>: the full path with single backslashes, without
; ".." and without a backslash at the end (except X:\). Empty when <path> is neither
; X:\... nor \\...: a relative one would depend on where the installer was started.
Function NostyraNormalizePath
  Exch $0 ; path, then the result
  Push $1
  Push $2

  StrCpy $1 $0 1 1
  StrCpy $2 $0 1 2
  ${If} $1 == ":"
    ${If} $2 != "\"
    ${AndIf} $2 != "/"
      StrCpy $0 ""
    ${EndIf}
  ${Else}
    StrCpy $1 $0 2
    ${If} $1 != "\\"
      StrCpy $0 ""
    ${EndIf}
  ${EndIf}

  ${If} $0 != ""
    System::Call 'kernel32::GetFullPathNameW(w r0, i ${NSIS_MAX_STRLEN}, w .r1, p 0) i .r2'
    ${If} $2 = 0
    ${OrIf} $2 >= ${NSIS_MAX_STRLEN}
      StrCpy $0 ""
    ${Else}
      StrCpy $0 $1
      StrLen $2 $0
      StrCpy $1 $0 1 -1
      ${If} $1 == "\"
      ${AndIf} $2 > 3
        StrCpy $0 $0 -1
      ${EndIf}
    ${EndIf}
  ${EndIf}

  Pop $2
  Pop $1
  Exch $0
FunctionEnd

; ${NostyraIsUnderFolder} <path> <folder> <result>: 1 when <path> is <folder> or inside it.
; Letter case does not count; "C:\OneDrive2" is not inside "C:\OneDrive".
Function NostyraIsUnderFolder
  Exch $0 ; folder
  Exch
  Exch $1 ; path
  Push $2

  ${If} $0 == ""
    StrCpy $0 0
  ${Else}
    StrCpy $2 $0 1 -1
    ${If} $2 != "\"
      StrCpy $0 "$0\"
    ${EndIf}
    StrCpy $2 $1 1 -1
    ${If} $2 != "\"
      StrCpy $1 "$1\"
    ${EndIf}
    StrLen $2 $0
    StrCpy $1 $1 $2
    ${If} $1 == $0
      StrCpy $0 1
    ${Else}
      StrCpy $0 0
    ${EndIf}
  ${EndIf}

  Pop $2
  Pop $1
  Exch $0
FunctionEnd

; ${NostyraIsInOneDrive} <path> <result>: 1 when a OneDrive client of this user syncs <path>.
Function NostyraIsInOneDrive
  Exch $0 ; path, then the result
  Push $1
  Push $2

  ReadEnvStr $1 "OneDrive"
  ${NostyraIsUnderFolder} "$0" "$1" $2
  ${If} $2 = 0
    ReadEnvStr $1 "OneDriveConsumer"
    ${NostyraIsUnderFolder} "$0" "$1" $2
  ${EndIf}
  ${If} $2 = 0
    ReadEnvStr $1 "OneDriveCommercial"
    ${NostyraIsUnderFolder} "$0" "$1" $2
  ${EndIf}
  StrCpy $0 $2

  Pop $2
  Pop $1
  Exch $0
FunctionEnd

; ${NostyraChooseDefaultDataDir} <documents> <profile> <result>
; ${NostyraDefaultDataDir} <result>
; Documents\Nostyra, as in the app. In OneDrive the profile folder is better (a synced
; database can break), but a library that is already in Documents stays the default: with
; another folder it would look lost.
Function NostyraChooseDefaultDataDir
  Exch $0 ; profile
  Exch
  Exch $1 ; documents
  Push $2

  ${If} $1 == ""
    StrCpy $0 "$0\Nostyra"
  ${ElseIf} ${FileExists} "$1\Nostyra\nostyra.db"
    StrCpy $0 "$1\Nostyra"
  ${Else}
    ${NostyraIsInOneDrive} "$1" $2
    ${If} $2 = 1
      StrCpy $0 "$0\Nostyra"
    ${Else}
      StrCpy $0 "$1\Nostyra"
    ${EndIf}
  ${EndIf}

  Pop $2
  Pop $1
  Exch $0
FunctionEnd

; ${NostyraClassifyDataDir} <dir> <result>, the first that fits:
;   cloud    holds nostyra-cloud, the folder that cloud saves sync through
;   library  holds nostyra.db, the library of an earlier Nostyra
;   onedrive a OneDrive client syncs it
;   plain    none of these
Function NostyraClassifyDataDir
  Exch $0 ; dir, then the result
  Push $1

  ${NostyraIsInOneDrive} "$0" $1
  ${If} ${FileExists} "$0\nostyra-cloud\*.*"
    StrCpy $0 "cloud"
  ${ElseIf} ${FileExists} "$0\nostyra.db"
    StrCpy $0 "library"
  ${ElseIf} $1 = 1
    StrCpy $0 "onedrive"
  ${Else}
    StrCpy $0 "plain"
  ${EndIf}

  Pop $1
  Exch $0
FunctionEnd

!endif
