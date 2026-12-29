# End-to-end test of the Windows installer: silent install, install over it, upgrade,
# a running game, uninstall. Run scripts\build-portable.ps1 and scripts\build-installer.ps1
# first. Installs into a temporary folder of its own, without shortcuts, and never starts
# the app. The installer always uses the same registry keys of the user: never run two of
# these at once, and not while Nostyra is installed (the script then stops with exit code 2).
# Exit code: 0 = no FAIL, 1 = FAIL, 2 = this PC is not fit for the test, nothing was done.
# ASCII only: Windows PowerShell 5.1 reads this file as ANSI.
$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$version = (Get-Content (Join-Path $repoRoot 'apps\launcher\src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json).version
$stage = Join-Path $repoRoot "dist\Nostyra-$version-windows-x64-portable"
$zip = "$stage.zip"
$installer = Join-Path $repoRoot "dist\Nostyra-$version-windows-x64-setup.exe"
$oldOut = Join-Path $repoRoot 'target\installer-test'
$oldInstaller = Join-Path $oldOut 'Nostyra-0.0.1-windows-x64-setup.exe'

$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nostyra'
$vendorKey = 'HKCU:\Software\Nostyra' # keeps the install folder, also after an uninstall
$appData = Join-Path $env:APPDATA 'Nostyra'
$locationFile = Join-Path $appData 'config\data-location.txt'
$romFile = Join-Path $appData 'config\installer-rom-folder.txt'
$documents = [Environment]::GetFolderPath('MyDocuments')
$profileDir = Join-Path $env:USERPROFILE 'Nostyra'
$documentsDir = if ($documents) { Join-Path $documents 'Nostyra' } else { $profileDir }

function Stop-Unfit([string]$reason) {
    Write-Host "Not tested: $reason"
    exit 2
}

# --- Guards: nothing is written before all of them passed.
if (Test-Path $uninstallKey) { Stop-Unfit 'Nostyra is installed for this user. Uninstall it first.' }
if ((Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run').PSObject.Properties['Nostyra']) {
    Stop-Unfit 'Nostyra starts with Windows; the uninstaller would remove that entry.'
}
foreach ($path in $installer, $stage, $zip) {
    if (-not (Test-Path -LiteralPath $path)) { Stop-Unfit "missing $path (run build-portable.ps1, then build-installer.ps1)" }
}
# The same rule as NostyraDetectFirstSetup. On a first setup the installer writes to the
# real profile: allowed only where all of it is new, so that it can be taken away again.
$hasLocation = (Test-Path -LiteralPath $locationFile) -and [IO.File]::ReadAllText($locationFile).Trim()
$firstSetup = -not $hasLocation -and -not (Test-Path -LiteralPath (Join-Path $appData 'data\nostyra.db'))
if ($firstSetup) {
    foreach ($path in $locationFile, $romFile, $documentsDir, $profileDir) {
        if (Test-Path -LiteralPath $path) { Stop-Unfit "$path exists, but no data folder is set: the installer would change this profile." }
    }
}

# --- Helpers
$script:failed = 0
$script:passed = 0

function Test-Case([string]$name, [scriptblock]$body) {
    try {
        & $body
        $script:passed++
        Write-Host "PASS $name"
    } catch {
        $script:failed++
        Write-Host "FAIL $name - $($_.Exception.Message)"
    }
}

function Assert-That([bool]$ok, [string]$message) { if (-not $ok) { throw $message } }

# "relative path|hash" of every file, sorted; folders end with a backslash.
function Get-Manifest([string]$root) {
    if (-not (Test-Path -LiteralPath $root)) { return '(missing)' }
    Get-ChildItem -LiteralPath $root -Recurse -Force | ForEach-Object {
        $name = $_.FullName.Substring($root.Length + 1)
        if ($_.PSIsContainer) { "$name\" } else { "$name|$((Get-FileHash -LiteralPath $_.FullName).Hash)" }
    } | Sort-Object
}

function Assert-Same($expected, $actual, [string]$what) {
    $diff = @(Compare-Object @($expected) @($actual) | Select-Object -First 5 | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" })
    Assert-That ($diff.Count -eq 0) "$what changed: $($diff -join '; ')"
}

function Get-KeyText([string]$path) {
    if (-not (Test-Path $path)) { return '(missing)' }
    $file = Join-Path $temp 'key.reg'
    reg.exe export ($path -replace '^HKCU:', 'HKCU') $file /y | Out-Null
    [IO.File]::ReadAllText($file)
}

# Waits for child processes, too: the uninstaller goes on in a copy of itself.
function Invoke-Setup([string]$exe, [string]$arguments) {
    (Start-Process -FilePath $exe -ArgumentList $arguments -PassThru -Wait).ExitCode
}

# Without /D= the installer has to find the folder by itself. Checked first, so that a
# mistake cannot install into the real default folder.
function Install-Over([string]$exe) {
    Assert-That ((Get-Item "$vendorKey\Nostyra").GetValue('') -eq $inst) 'the registry does not name the test folder'
    Invoke-Setup $exe '/S /NS'
}

function Assert-Installed([string]$expectedVersion) {
    Assert-Same $expectedFiles (Get-Manifest $inst | Where-Object { $_ -notlike 'uninstall.exe|*' }) 'installed files'
    Assert-That (Test-Path -LiteralPath "$inst\uninstall.exe") 'no uninstall.exe'
    $entry = Get-ItemProperty $uninstallKey
    Assert-That ($entry.DisplayVersion -eq $expectedVersion) "DisplayVersion is $($entry.DisplayVersion), not $expectedVersion"
    Assert-That ($entry.InstallLocation -eq "`"$inst`"") "InstallLocation is $($entry.InstallLocation)"
}

function Get-Shortcuts {
    foreach ($folder in 'Desktop', 'Programs') {
        $link = Join-Path ([Environment]::GetFolderPath($folder)) 'Nostyra.lnk'
        if (Test-Path -LiteralPath $link) { "$link|$((Get-FileHash -LiteralPath $link).Hash)" } else { "$link|none" }
    }
}

function Get-DistHashes { foreach ($path in $zip, $installer) { "$path|$((Get-FileHash -LiteralPath $path).Hash)" } }

function Restore-VendorKey {
    if (Test-Path $vendorKey) { Remove-Item -Recurse -Force $vendorKey }
    if ($vendorBefore -ne '(missing)') {
        # reg writes its success message to stderr, which would count as an error here.
        $ErrorActionPreference = 'Continue'
        reg.exe import "$temp\vendor-before.reg" 2>$null
        if ($LASTEXITCODE -ne 0) { throw "could not restore $vendorKey" }
    }
}

# --- State before
$temp = Join-Path $env:TEMP "nostyra-installer-test-$([guid]::NewGuid().ToString('N'))"
# "Thu muc cai Nostyra" with Vietnamese letters.
$inst = Join-Path $temp "Th$([char]0x01B0) m$([char]0x1EE5)c c$([char]0x00E0)i Nostyra"
$oldTemp = $env:TEMP, $env:TMP
$build = $null
$lock = $null
$vendorBefore = $null
$madeFirstSetup = $false
New-Item -ItemType Directory -Path $temp, "$temp\tmp" | Out-Null
$appDataFolders = @($appData, (Join-Path $appData 'config') | Where-Object { -not (Test-Path -LiteralPath $_) })

try {
    $appDataBefore = Get-Manifest $appData
    $shortcutsBefore = Get-Shortcuts
    $distBefore = Get-DistHashes
    $stageBefore = Get-Manifest $stage
    $expectedFiles = $stageBefore | Where-Object { $_ -notlike 'portable.txt|*' }
    $vendorBefore = Get-KeyText $vendorKey
    if ($vendorBefore -ne '(missing)') { Copy-Item -LiteralPath "$temp\key.reg" "$temp\vendor-before.reg" }

    # The old version for T3 takes the longest: built while T1 and T2 run.
    $build = Start-Process (Get-Process -Id $PID).Path -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput "$temp\build.log" -RedirectStandardError "$temp\build-errors.log" `
        -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSScriptRoot\build-installer.ps1`" -VersionOverride 0.0.1 -OutDir `"$oldOut`""
    $null = $build.Handle # without it, ExitCode stays empty
    # The copy that an uninstaller makes of itself stays behind: let it be inside $temp.
    $env:TEMP = $env:TMP = "$temp\tmp"

    Test-Case 'T1 silent install' {
        $script:madeFirstSetup = $firstSetup
        $code = Invoke-Setup $installer "/S /NS /D=$inst"
        Assert-That ($code -eq 0) "exit code $code"
        Assert-Installed $version
        Assert-That (-not (Test-Path -LiteralPath "$inst\portable.txt")) 'portable.txt was installed'
        foreach ($line in Get-Content (Join-Path $PSScriptRoot 'own-cores.txt')) {
            if (-not $line.Trim() -or $line.Trim().StartsWith('#')) { continue }
            $dll = "$(($line.Trim() -split '\s+')[1]).dll"
            Assert-That (Test-Path -LiteralPath "$inst\$dll") "no $dll"
        }
        Assert-Same $shortcutsBefore (Get-Shortcuts) 'shortcuts'
        if (-not $firstSetup) { Assert-Same $appDataBefore (Get-Manifest $appData) $appData }
    }
    if ($script:failed) { throw 'the other cases need the installed copy of T1' }
    $appDataInstalled = Get-Manifest $appData

    Test-Case 'T2 install over the same version' {
        $code = Install-Over $installer
        Assert-That ($code -eq 0) "exit code $code"
        Assert-Installed $version
    }

    Test-Case 'T3 upgrade from an older version' {
        $build.WaitForExit()
        if ($build.ExitCode -ne 0) {
            Get-Content "$temp\build.log", "$temp\build-errors.log" | Select-Object -Last 15 | Write-Host
            throw 'build-installer.ps1 -VersionOverride failed'
        }
        $code = Install-Over $oldInstaller
        Assert-That ($code -eq 0) "0.0.1: exit code $code"
        Assert-Installed '0.0.1'
        # The launcher would find a core that the new version no longer has.
        [IO.File]::WriteAllText("$inst\nostyra_old_libretro.dll", 'old core')
        $code = Install-Over $installer
        Assert-That ($code -eq 0) "exit code $code"
        Assert-Installed $version
        Assert-Same $appDataInstalled (Get-Manifest $appData) $appData
    }

    Test-Case 'T4 a game is running' {
        # Like a running program, the open file cannot be written to.
        $script:lock = [IO.File]::Open("$inst\nostyra-runner.exe", 'Open', 'Read', 'Read')
        $files = Get-Manifest $inst
        $key = Get-KeyText $uninstallKey
        $code = Install-Over $installer
        Assert-That ($code -ne 0) 'the installer went on'
        Assert-Same $files (Get-Manifest $inst) 'after the install: files'
        Assert-That ($key -eq (Get-KeyText $uninstallKey)) 'after the install: the uninstall key changed'
        # _?= keeps the uninstaller in this process, for its exit code. Last, and no quotes.
        $code = Invoke-Setup "$inst\uninstall.exe" "/S _?=$inst"
        Assert-That ($code -ne 0) 'the uninstaller went on'
        Assert-Same $files (Get-Manifest $inst) 'after the uninstall: files'
        Assert-That ($key -eq (Get-KeyText $uninstallKey)) 'after the uninstall: the uninstall key changed'
        $script:lock.Dispose()
        $code = Install-Over $installer
        Assert-That ($code -eq 0) "game closed: exit code $code"
        Assert-Installed $version
    }

    Test-Case 'T5 silent uninstall' {
        if ($script:lock) { $script:lock.Dispose() }
        $code = Invoke-Setup "$inst\uninstall.exe" '/S'
        Assert-That ($code -eq 0) "exit code $code"
        Assert-That (-not (Test-Path -LiteralPath $inst)) 'the install folder is still there'
        Assert-That (-not (Test-Path $uninstallKey)) 'the uninstall key is still there'
        Assert-Same $appDataInstalled (Get-Manifest $appData) $appData
        Assert-Same $shortcutsBefore (Get-Shortcuts) 'shortcuts'
        Restore-VendorKey
        Assert-That ($vendorBefore -eq (Get-KeyText $vendorKey)) "$vendorKey is not as before"
    }

    Test-Case 'T6 portable copy and downloads untouched' {
        Assert-Same $stageBefore (Get-Manifest $stage) $stage
        Assert-That (Test-Path -LiteralPath "$stage\portable.txt") 'portable.txt is gone'
        Assert-Same $distBefore (Get-DistHashes) 'dist'
    }

    if ($firstSetup) {
        # After the uninstall: the choice and the folder have to outlive it.
        Test-Case 'T7 first setup' {
            $dataDir = $documentsDir
            foreach ($root in $env:OneDrive, $env:OneDriveConsumer, $env:OneDriveCommercial) {
                if ($root -and "$documents\".StartsWith($root.TrimEnd('\') + '\', 'OrdinalIgnoreCase')) { $dataDir = $profileDir }
            }
            $expected = (New-Object Text.UTF8Encoding $false).GetBytes($dataDir)
            $written = [IO.File]::ReadAllBytes($locationFile)
            Assert-That ([BitConverter]::ToString($written) -eq [BitConverter]::ToString($expected)) "data-location.txt does not hold $dataDir"
            Assert-That (Test-Path -LiteralPath $dataDir -PathType Container) "$dataDir was not created"
            Assert-That (-not (Test-Path -LiteralPath $romFile)) 'installer-rom-folder.txt was written'
        }
    } else {
        Write-Host 'SKIP T7 (existing Nostyra data on this profile)'
    }
} catch {
    $script:failed++
    Write-Host "FAIL stopped - $($_.Exception.Message)"
} finally {
    if ($lock) { $lock.Dispose() }
    if ($build) { $build.WaitForExit() }
    Test-Case 'Clean-up' {
        # Uninstalls only the copy of this test.
        if ((Test-Path $uninstallKey) -and (Get-ItemProperty $uninstallKey).InstallLocation -eq "`"$inst`"") {
            $null = Invoke-Setup "$inst\uninstall.exe" '/S'
            Assert-That (-not (Test-Path $uninstallKey)) "could not uninstall $inst; the temporary folder $temp stays"
        }
        if ($null -ne $vendorBefore) { Restore-VendorKey }
        if ($madeFirstSetup) {
            # All of this was missing before. Delete() refuses a folder that is not empty.
            if (Test-Path -LiteralPath $locationFile) { Remove-Item -LiteralPath $locationFile }
            [array]::Reverse($appDataFolders)
            foreach ($folder in @($documentsDir, $profileDir | Select-Object -Unique) + $appDataFolders) {
                if (Test-Path -LiteralPath $folder) { [IO.Directory]::Delete($folder) }
            }
        }
        if ($null -ne $appDataBefore) { Assert-Same $appDataBefore (Get-Manifest $appData) $appData }
        if (Test-Path -LiteralPath $oldOut) { Remove-Item -Recurse -Force -LiteralPath $oldOut }
        $env:TEMP, $env:TMP = $oldTemp
        Remove-Item -Recurse -Force -LiteralPath $temp
    }
    $env:TEMP, $env:TMP = $oldTemp
}

Write-Host "PASS $($script:passed), FAIL $($script:failed)"
if ($script:failed) { exit 1 }
