; A silent program that runs one helper of nostyra-installer-helpers.nsh and writes the
; result to a file; it installs nothing. Built and run by
; scripts/test-windows-installer-helpers.ps1 (makensis /DTEST_OUTFILE=<exe>):
;   /OP=write      /A=<text>       /OUT=<file>   <text> itself goes to <file>
;   /OP=hastext    /A=<file>       /OUT=<file>
;   /OP=normalize  /A=<path>       /OUT=<file>
;   /OP=under      /A=<path>       /B=<folder>   /OUT=<file>
;   /OP=classify   /A=<dir>        /OUT=<file>
;   /OP=default    /A=<documents>  /B=<profile>  /OUT=<file>
; Exit codes: 0 done, 3 result not written, 4 a helper changed a register or the stack.
Unicode true
Name "Nostyra installer helpers test"
OutFile "${TEST_OUTFILE}"
RequestExecutionLevel user
SilentInstall silent

!include "${__FILEDIR__}\nostyra-installer-helpers.nsh"

Var Op
Var A
Var B
Var Out
Var Result

Section
  ${GetParameters} $R0
  ${GetOptions} "$R0" "/OP=" $Op
  ${GetOptions} "$R0" "/A=" $A
  ${GetOptions} "$R0" "/B=" $B
  ${GetOptions} "$R0" "/OUT=" $Out

  Push "bottom"
  StrCpy $0 "r0"
  StrCpy $1 "r1"
  StrCpy $2 "r2"
  StrCpy $3 "r3"
  StrCpy $4 "r4"
  StrCpy $5 "r5"
  StrCpy $6 "r6"

  ${Select} $Op
    ${Case} "write"
      StrCpy $Result $A
    ${Case} "hastext"
      ${NostyraFileHasText} "$A" $Result
    ${Case} "normalize"
      ${NostyraNormalizePath} "$A" $Result
    ${Case} "under"
      ${NostyraIsUnderFolder} "$A" "$B" $Result
    ${Case} "classify"
      ${NostyraClassifyDataDir} "$A" $Result
    ${Case} "default"
      ${NostyraChooseDefaultDataDir} "$A" "$B" $Result
  ${EndSelect}
  ${NostyraWriteUtf8File} "$Out" "$Result" $R1
  ${If} $R1 <> 1
    SetErrorLevel 3
    Quit
  ${EndIf}

  Pop $R2
  ${If} "$0$1$2$3$4$5$6$R2" != "r0r1r2r3r4r5r6bottom"
    SetErrorLevel 4
    Quit
  ${EndIf}
SectionEnd
