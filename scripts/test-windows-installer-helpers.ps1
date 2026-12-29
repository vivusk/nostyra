# Tests the path and file helpers of the Windows installer
# (apps\launcher\src-tauri\windows-installer\nostyra-installer-helpers.nsh): builds
# helpers-test.nsi with Tauri's NSIS and compares the bytes it writes. Works only in a
# temporary folder of its own. Prints PASS n/n, or the failures and exit code 1.
# Needs %LOCALAPPDATA%\tauri\NSIS (the Tauri CLI downloads it for the first installer).
# ASCII only: Windows PowerShell 5.1 reads this file as ANSI.
$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$script = Join-Path $repoRoot 'apps\launcher\src-tauri\windows-installer\helpers-test.nsi'
$makensis = Join-Path $env:LOCALAPPDATA 'tauri\NSIS\makensis.exe'
if (-not (Test-Path $makensis)) { throw "missing $makensis (run scripts\build-installer.ps1 once)" }

$temp = Join-Path ([IO.Path]::GetTempPath()) "nostyra-installer-helpers-$([guid]::NewGuid().ToString('N'))"
$exe = Join-Path $temp 'helpers-test.exe'
$resultFile = Join-Path $temp 'result.txt'
$utf8 = New-Object System.Text.UTF8Encoding $false
$oneDriveVars = 'OneDrive', 'OneDriveConsumer', 'OneDriveCommercial'
$savedVars = @{}
foreach ($var in $oneDriveVars) { $savedVars[$var] = [Environment]::GetEnvironmentVariable($var) }
$script:passed = 0
$script:total = 0

function Test-That([string]$name, [bool]$ok, [string]$detail) {
    $script:total++
    if ($ok) { $script:passed++ } else { Write-Host "FAIL $name $detail" }
}

function Invoke-Helper([string]$op, [string]$a, [string]$b, [string]$out) {
    $process = Start-Process $exe -PassThru -Wait -ArgumentList "/S /OP=$op /A=`"$a`" /B=`"$b`" /OUT=`"$out`""
    return $process.ExitCode
}

# Runs a helper and compares its result, byte for byte.
function Test-Helper([string]$name, [string]$op, [string]$a, [string]$b, [string]$expected) {
    if (Test-Path -LiteralPath $resultFile) { Remove-Item -LiteralPath $resultFile }
    $code = Invoke-Helper $op $a $b $resultFile
    [byte[]]$actual = @()
    if (Test-Path -LiteralPath $resultFile) { $actual = [IO.File]::ReadAllBytes($resultFile) }
    $same = [BitConverter]::ToString($actual) -eq [BitConverter]::ToString($utf8.GetBytes($expected))
    Test-That "${op}: $name" ($code -eq 0 -and $same) "(exit $code, got '$($utf8.GetString($actual))', expected '$expected')"
}

function New-Folder([string]$name) {
    $path = Join-Path $temp $name
    New-Item -ItemType Directory -Force $path | Out-Null
    return $path
}

# OneDrive clients set these for every process; the helper reads its own copy.
function Set-OneDrive([string]$name, [string]$value) {
    foreach ($var in $oneDriveVars) { [Environment]::SetEnvironmentVariable($var, $null) }
    if ($name) { [Environment]::SetEnvironmentVariable($name, $value) }
}

try {
    New-Item -ItemType Directory $temp | Out-Null
    & $makensis /V2 "/DTEST_OUTFILE=$exe" $script
    if ($LASTEXITCODE -ne 0) { throw 'makensis failed' }
    Set-OneDrive

    # "Du lieu Nostyra ROM\thu muc" with Vietnamese letters, and a letter outside the BMP.
    $vietnamese = "C:\Games\D$([char]0x1EEF) li$([char]0x1EC7)u Nostyra ROM\th$([char]0x01B0) m$([char]0x1EE5)c"
    $emoji = "C:\Games\" + [char]::ConvertFromUtf32(0x1F3AE)
    foreach ($case in @(
            @{ Name = 'new file and parent folder'; Text = $vietnamese; Old = $null },
            @{ Name = 'over a file with text'; Text = $vietnamese; Old = ('C:\old folder\' * 40) },
            @{ Name = 'over a blank file'; Text = 'C:\Games'; Old = " `r`n" },
            @{ Name = 'surrogate pair'; Text = $emoji; Old = $null })) {
        $folder = Join-Path $temp "write-$($script:total)\config D$([char]0x1EEF)"
        $file = Join-Path $folder 'data-location.txt'
        if ($null -ne $case.Old) {
            New-Item -ItemType Directory $folder | Out-Null
            [IO.File]::WriteAllText($file, $case.Old, $utf8)
        }
        $code = Invoke-Helper 'write' $case.Text '' $file
        $same = (Test-Path -LiteralPath $file) -and
            [BitConverter]::ToString([IO.File]::ReadAllBytes($file)) -eq [BitConverter]::ToString($utf8.GetBytes($case.Text))
        Test-That "write: $($case.Name)" ($code -eq 0 -and $same) "(exit $code)"
        Test-That "write: $($case.Name), no temporary file" (-not (Test-Path -LiteralPath "$file.tmp")) ''
    }
    $blocked = New-Folder 'write-blocked\data-location.txt'
    Test-That 'write: a folder in the way is reported' ((Invoke-Helper 'write' 'C:\Games' '' $blocked) -eq 3) ''
    Test-That 'write: a folder in the way, no temporary file' (-not (Test-Path -LiteralPath "$blocked.tmp")) ''

    $textFile = Join-Path $temp 'text.txt'
    Test-Helper 'missing file' 'hastext' (Join-Path $temp 'missing.txt') '' '0'
    foreach ($case in @(@('', '0'), @(" `t`r`n", '0'), @("`r`nD:\Data", '1'))) {
        [IO.File]::WriteAllText($textFile, $case[0], $utf8)
        Test-Helper "$($case[0].Length) characters" 'hastext' $textFile '' $case[1]
    }

    Test-Helper 'backslash at the end' 'normalize' 'C:\Games\ROMs\' '' 'C:\Games\ROMs'
    Test-Helper 'drive' 'normalize' 'D:\' '' 'D:\'
    Test-Helper 'dots' 'normalize' 'C:\Games\..\Data' '' 'C:\Data'
    Test-Helper 'share' 'normalize' '\\nas\games\roms' '' '\\nas\games\roms'
    Test-Helper 'letters' 'normalize' $vietnamese '' $vietnamese
    Test-Helper 'relative' 'normalize' 'Games\ROMs' '' ''
    Test-Helper 'relative to a drive' 'normalize' 'C:Games' '' ''
    Test-Helper 'empty' 'normalize' '' '' ''

    Test-Helper 'same folder' 'under' 'c:\games' 'C:\Games\' '1'
    Test-Helper 'inside' 'under' 'C:\Games\ROMs\SNES' 'C:\Games' '1'
    Test-Helper 'same start of the name' 'under' 'C:\Games2' 'C:\Games' '0'
    Test-Helper 'parent' 'under' 'C:\' 'C:\Games' '0'
    Test-Helper 'no folder' 'under' 'C:\Games' '' '0'

    $cloud = New-Folder 'cloud'
    New-Folder 'cloud\nostyra-cloud' | Out-Null
    $library = New-Folder 'library'
    New-Item -ItemType File (Join-Path $library 'nostyra.db') | Out-Null
    $both = New-Folder 'both'
    New-Folder 'both\nostyra-cloud' | Out-Null
    New-Item -ItemType File (Join-Path $both 'nostyra.db') | Out-Null
    $plain = New-Folder 'plain'
    Test-Helper 'cloud save folder' 'classify' $cloud '' 'cloud'
    Test-Helper 'library' 'classify' $library '' 'library'
    Test-Helper 'cloud save folder with a library' 'classify' $both '' 'cloud'
    Test-Helper 'empty folder' 'classify' $plain '' 'plain'
    $oneDrive = New-Folder 'OneDrive'
    foreach ($var in $oneDriveVars) {
        Set-OneDrive $var $oneDrive
        Test-Helper "inside $var" 'classify' (Join-Path $oneDrive 'Documents\Nostyra') '' 'onedrive'
    }
    Test-Helper 'beside OneDrive' 'classify' "$oneDrive - backup" '' 'plain'

    $documents = New-Folder 'OneDrive\Documents'
    $userProfile = New-Folder 'profile'
    Set-OneDrive
    Test-Helper 'Documents on this PC' 'default' $documents $userProfile "$documents\Nostyra"
    Test-Helper 'no Documents folder' 'default' '' $userProfile "$userProfile\Nostyra"
    Set-OneDrive 'OneDrive' $oneDrive
    Test-Helper 'Documents in OneDrive' 'default' $documents $userProfile "$userProfile\Nostyra"
    New-Item -ItemType File (Join-Path (New-Folder 'OneDrive\Documents\Nostyra') 'nostyra.db') | Out-Null
    Test-Helper 'library in OneDrive Documents' 'default' $documents $userProfile "$documents\Nostyra"
} finally {
    foreach ($var in $oneDriveVars) { [Environment]::SetEnvironmentVariable($var, $savedVars[$var]) }
    if (Test-Path -LiteralPath $temp) { Remove-Item -Recurse -Force -LiteralPath $temp }
}

if ($script:passed -ne $script:total) {
    Write-Host "FAIL $($script:total - $script:passed) of $($script:total)"
    exit 1
}
Write-Host "PASS $($script:passed)/$($script:total)"
