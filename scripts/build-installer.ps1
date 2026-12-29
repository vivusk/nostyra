# Builds the Windows installer: .\dist\Nostyra-<version>-windows-x64-setup.exe (NSIS, per
# user, no administrator rights). Run scripts\build-portable.ps1 first: this packs the
# files of its stage folder .\dist\Nostyra-<version>-windows-x64-portable again, without
# portable.txt, so both downloads carry the same binaries. Nothing is compiled or signed.
# The pages and checks of the installer are in apps\launcher\src-tauri\windows-installer.
# ASCII only: Windows PowerShell 5.1 reads this file as ANSI.
param(
    # Folder for the installer; default .\dist.
    [string]$OutDir,
    # Only for upgrade tests: another version number for the same files. Needs -OutDir.
    [string]$VersionOverride
)
$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$launcher = Join-Path $repoRoot 'apps\launcher'
$distDir = Join-Path $repoRoot 'dist'
$conf = Get-Content (Join-Path $launcher 'src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json
$stage = Join-Path $distDir "Nostyra-$($conf.version)-windows-x64-portable"
$work = Join-Path $repoRoot 'target\installer'
$payload = Join-Path $work 'payload'
$release = Join-Path $work 'release'

# Absolute, without the \\?\ prefix that Rust tools print.
function Get-PlainPath([string]$path) { [IO.Path]::GetFullPath(($path -replace '^\\\\\?\\', '')) }

if (-not $OutDir) { $OutDir = $distDir }
$OutDir = Get-PlainPath $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutDir)
$version = $conf.version
if ($VersionOverride) {
    if ($VersionOverride -notmatch '^\d+\.\d+\.\d+$') { throw "-VersionOverride '$VersionOverride' is not x.y.z" }
    if ($OutDir.TrimEnd('\') -eq (Get-PlainPath $distDir)) { throw '-VersionOverride needs an -OutDir other than dist' }
    $version = $VersionOverride
}

$cli = (Get-Content (Join-Path $launcher 'package.json') -Raw | ConvertFrom-Json).devDependencies.'@tauri-apps/cli'
if ($cli -ne '2.12.3') {
    throw "@tauri-apps/cli is $cli, not 2.12.3: re-sync windows-installer/installer.nsi with the Tauri NSIS template of the new CLI, then update this check"
}

# Our own cores: "<cargo package> <library stem>" per line, # = comment.
$ownCores = @(Get-Content (Join-Path $PSScriptRoot 'own-cores.txt') |
    ForEach-Object { $_.Trim() } | Where-Object { $_ -and -not $_.StartsWith('#') } |
    ForEach-Object {
        $package, $stem, $null = $_ -split '\s+'
        if (-not $stem) { throw "own-cores.txt: no library stem for '$package'" }
        "$stem.dll"
    })
if ($ownCores.Count -eq 0) { throw 'own-cores.txt lists no core' }

$payloadItems = @('nostyra-runner.exe', 'vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll',
    'RELEASE-NOTES.md', 'libretro-database', 'shaders', 'licenses') + $ownCores
foreach ($item in @('Nostyra.exe') + $payloadItems) {
    if (-not (Test-Path (Join-Path $stage $item))) { throw "missing $stage\$item (run scripts\build-portable.ps1 first)" }
}
$stageCores = @(Get-ChildItem $stage -Filter '*_libretro.dll')
if ($stageCores.Count -ne $ownCores.Count) { throw "$($stageCores.Count) cores in $stage, expected $($ownCores.Count)" }
if (Test-Path (Join-Path $stage 'data')) {
    throw "$stage\data exists (this portable copy was run). Close Nostyra, move that data folder somewhere safe, then run scripts\build-portable.ps1 again."
}

if (Test-Path $work) { Remove-Item -Recurse -Force $work }
New-Item -ItemType Directory -Force $payload, $release | Out-Null
Copy-Item (Join-Path $stage 'Nostyra.exe') $release
foreach ($item in $payloadItems) { Copy-Item -Recurse (Join-Path $stage $item) $payload }

# Written here, not in tauri.installer.conf.json: a new core needs only its line in own-cores.txt.
$coreResources = [ordered]@{}
foreach ($dll in $ownCores) { $coreResources["../../../target/installer/payload/$dll"] = $dll }
$coresConfig = Join-Path $work 'own-cores.json'
@{ bundle = @{ resources = $coreResources } } | ConvertTo-Json -Depth 4 | Set-Content -Encoding ascii $coresConfig
$configs = @('--config', 'src-tauri/tauri.installer.conf.json', '--config', $coresConfig)
if ($VersionOverride) {
    $versionConfig = Join-Path $work 'version-override.json'
    @{ version = $VersionOverride } | ConvertTo-Json | Set-Content -Encoding ascii $versionConfig
    $configs += '--config', $versionConfig
}

# The CLI takes the exe from, and writes to, <CARGO_TARGET_DIR>\release.
$oldTargetDir = $env:CARGO_TARGET_DIR
Push-Location $launcher
# npx prints progress on stderr: judge it by its exit code only.
$ErrorActionPreference = 'Continue'
try {
    $env:CARGO_TARGET_DIR = $work
    npx tauri bundle --bundles nsis --no-sign --no-binary-patching @configs
    if ($LASTEXITCODE -ne 0) { throw 'tauri bundle failed' }
} finally {
    $env:CARGO_TARGET_DIR = $oldTargetDir
    Pop-Location
    $ErrorActionPreference = 'Stop'
}

# What went into the installer: only payload files, all of them, and no portable.txt.
$nsi = Join-Path $release 'nsis\x64\installer.nsi'
if (-not (Test-Path $nsi)) { throw "missing $nsi" }
$lines = Get-Content -Encoding utf8 $nsi
if ($lines -match 'portable\.txt') { throw "$nsi names portable.txt" }
$packed = @{}
foreach ($line in $lines) {
    if ($line -match '^\s*File /a "/oname=([^"]+)" "([^"]+)"') { $packed[$Matches[1]] = Get-PlainPath $Matches[2] }
}
$payloadFiles = @(Get-ChildItem -Recurse -File $payload)
foreach ($file in $payloadFiles) {
    $name = $file.FullName.Substring($payload.Length + 1)
    if ($packed[$name] -ne $file.FullName) { throw "$name is not in the installer, or from another place: '$($packed[$name])'" }
}
if ($packed.Count -ne $payloadFiles.Count) { throw "$($packed.Count) files in the installer, $($payloadFiles.Count) in $payload" }
$mainLine = @($lines -match '^!define MAINBINARYSRCPATH "')
if ($mainLine.Count -ne 1) { throw "$nsi has no MAINBINARYSRCPATH" }
$mainExe = Get-PlainPath ($mainLine[0] -replace '^!define MAINBINARYSRCPATH "([^"]*)".*$', '$1')
if ($mainExe -ne (Join-Path $release 'Nostyra.exe')) { throw "the installer takes its exe from $mainExe" }
if ((Get-FileHash $mainExe).Hash -ne (Get-FileHash (Join-Path $stage 'Nostyra.exe')).Hash) { throw "the bundler changed $mainExe" }

New-Item -ItemType Directory -Force $OutDir | Out-Null
$installer = Join-Path $OutDir "Nostyra-$version-windows-x64-setup.exe"
Copy-Item -Force (Join-Path $release "bundle\nsis\Nostyra_${version}_x64-setup.exe") $installer
$size = [math]::Round((Get-Item $installer).Length / 1MB, 1)
Write-Host "Files: Nostyra.exe + $($packed.Count), with $($ownCores.Count) cores"
Write-Host "Installer: $installer ($size MB)"
Write-Host "SHA-256: $((Get-FileHash $installer).Hash.ToLowerInvariant())"
