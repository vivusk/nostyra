# Builds the Windows portable copy: .\dist\Nostyra-<version>-windows-x64-portable.zip
# (download, unzip, run Nostyra.exe; no installer). Layout beside the exes is what an
# unbundled Tauri app reads as its resource dir: libretro-database\ and shaders\, plus
# the Visual C++ runtime DLLs the runner needs and Nostyra's own emulator cores (the DLLs
# of scripts\own-cores.txt; the launcher looks for them beside its exe).
# portable.txt makes both exes keep their data in .\data\ (ipc_protocol::portable_dir).
# Needs the WebView2 runtime on the target PC (Windows 11; Windows 10 since 2021).
# Licence notices need cargo-about 0.9.2 (`cargo install cargo-about --version 0.9.2
# --locked --features cli`), Node.js and apps\launcher\node_modules (npm ci).
param(
    # Reuse target\release\*.exe and the core DLLs from an earlier build.
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$conf = Get-Content (Join-Path $repoRoot 'apps\launcher\src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json
$name = "Nostyra-$($conf.version)-windows-x64-portable"
$distDir = Join-Path $repoRoot 'dist'
$stage = Join-Path $distDir $name
$release = Join-Path $repoRoot 'target\release'
$database = Join-Path $repoRoot 'third-party\libretro-database'
$releaseNotes = Join-Path $repoRoot "docs\release-notes-v$($conf.version).md"
if (-not (Test-Path $releaseNotes)) { throw "missing $releaseNotes (write the release notes first)" }
# Our own cores: "<cargo package> <library stem>" per line, # = comment.
$ownCores = @(Get-Content (Join-Path $PSScriptRoot 'own-cores.txt') |
    ForEach-Object { $_.Trim() } | Where-Object { $_ -and -not $_.StartsWith('#') } |
    ForEach-Object {
        $package, $stem, $null = $_ -split '\s+'
        if (-not $stem) { throw "own-cores.txt: no library stem for '$package'" }
        [pscustomobject]@{ Package = $package; Dll = "$stem.dll" }
    })
if ($ownCores.Count -eq 0) { throw 'own-cores.txt lists no core' }
if (-not (Get-Command cargo-about -ErrorAction SilentlyContinue)) {
    throw 'cargo-about not found: cargo install cargo-about --version 0.9.2 --locked --features cli'
}
# Google Drive cloud saves: the OAuth client id + desktop "secret" (not confidential for native
# apps) are embedded at build time (option_env! in cloud_app_client_ids.rs), never committed.
# Taken from the user environment when this shell does not have them; without them the build
# ships Google Drive as "not available".
foreach ($var in 'NOSTYRA_GOOGLE_CLIENT_ID', 'NOSTYRA_GOOGLE_CLIENT_SECRET') {
    if (-not [Environment]::GetEnvironmentVariable($var)) {
        $userValue = [Environment]::GetEnvironmentVariable($var, 'User')
        if ($userValue) { [Environment]::SetEnvironmentVariable($var, $userValue) }
    }
    if (-not [Environment]::GetEnvironmentVariable($var)) {
        Write-Warning "$var is not set: this build has no Google Drive cloud saves"
    }
}

if (-not $SkipBuild) {
    Push-Location $repoRoot
    # cargo / npm print progress on stderr: Windows PowerShell turns redirected stderr
    # into errors, so judge the tools by their exit codes only.
    $ErrorActionPreference = 'Continue'
    # Source paths end up in the binaries (panic messages, C++ asserts). Those of the crates
    # lie below the user's profile and would publish the account name: leave that part out.
    $flagsBefore = $env:CARGO_ENCODED_RUSTFLAGS
    $clBefore = $env:CL
    $env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~"
    $env:CL = "/d1trimfile:`"$env:USERPROFILE\\`" $clBefore".Trim()
    try {
        cargo build --release -p nostyra-runner
        if ($LASTEXITCODE -ne 0) { throw 'runner build failed' }
        $corePackages = $ownCores | ForEach-Object { '-p', $_.Package }
        cargo build --release @corePackages
        if ($LASTEXITCODE -ne 0) { throw 'core build failed' }
        Push-Location 'apps\launcher'
        # --no-bundle: release exe + frontend only, no MSI/NSIS.
        npx tauri build --no-bundle
        if ($LASTEXITCODE -ne 0) { throw 'launcher build failed' }
        Pop-Location
    } finally {
        $env:CARGO_ENCODED_RUSTFLAGS = $flagsBefore
        $env:CL = $clBefore
        Pop-Location
        $ErrorActionPreference = 'Stop'
    }
}

# The stage folder is also a runnable portable copy: if someone ran it, it holds a
# `data\` folder (library, saves, logs). Never delete that; ask to move it first.
if (Test-Path (Join-Path $stage 'data')) {
    throw "$stage\data exists (this portable copy was run). Close Nostyra, move that data folder somewhere safe, then build again."
}
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force (Join-Path $stage 'libretro-database') | Out-Null

Copy-Item (Join-Path $release 'nostyra-launcher.exe') (Join-Path $stage 'Nostyra.exe')
Copy-Item (Join-Path $release 'nostyra-runner.exe') $stage
foreach ($core in $ownCores) {
    $source = Join-Path $release $core.Dll
    if (-not (Test-Path $source)) { throw "missing $source (build without -SkipBuild)" }
    Copy-Item $source $stage
}
$copied = @(Get-ChildItem $stage -Filter '*_libretro.dll')
if ($copied.Count -ne $ownCores.Count) { throw "$($copied.Count) cores in $stage, expected $($ownCores.Count)" }
$copied | ForEach-Object { Write-Host "core: $($_.Name) ($($_.Length) bytes)" }
# The runner (C++ deps) links the Visual C++ runtime dynamically; a fresh Windows may
# lack it, so ship it app-local (redistributable files, loaded from the exe folder).
# The launcher links it statically (tauri-build) and needs only the built-in UCRT.
foreach ($dll in 'vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll') {
    $source = Join-Path $env:SystemRoot "System32\$dll"
    if (-not (Test-Path $source)) { throw "$dll not found; install the Visual C++ Redistributable (x64)" }
    Copy-Item $source $stage
}
# No path of the build PC's user may be published (see the flags above). Without the zero
# bytes, UTF-16 text is found as well.
$profilePath = [regex]::Escape($env:USERPROFILE).Replace('\\', '[\\/]+')
foreach ($binary in Get-ChildItem $stage -File | Where-Object { $_.Extension -in '.exe', '.dll' }) {
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($binary.FullName)).Replace("`0", '')
    if ([regex]::IsMatch($text, $profilePath, 'IgnoreCase')) {
        throw "$($binary.Name) holds paths of this user account (build without -SkipBuild)"
    }
}
# Same resources as tauri.conf.json bundle.resources: top-level DAT files + metadat\.
Get-ChildItem $database -File | Copy-Item -Destination (Join-Path $stage 'libretro-database')
Copy-Item -Recurse (Join-Path $database 'metadat') (Join-Path $stage 'libretro-database\metadat')
Copy-Item -Recurse (Join-Path $repoRoot 'third-party\slang-shaders') (Join-Path $stage 'shaders')
# Licence texts that must travel with the binaries: Nostyra itself with its cores, rcheevos
# (MIT, compiled into the runner and launcher), the Noto Sans fonts (OFL-1.1, embedded in the
# runner and in the PSP and GameCube cores) and FFmpeg (LGPL-2.1, the ATRAC3+ decoder of the PSP core).
$licenses = Join-Path $stage 'licenses'
New-Item -ItemType Directory -Force $licenses | Out-Null
Copy-Item (Join-Path $repoRoot 'LICENSE') (Join-Path $licenses 'Nostyra-GPL-3.0.txt')
Copy-Item (Join-Path $repoRoot 'third-party\rcheevos\LICENSE') (Join-Path $licenses 'rcheevos-MIT.txt')
Copy-Item (Join-Path $repoRoot 'assets\fonts\OFL.txt') (Join-Path $licenses 'NotoSans-OFL-1.1.txt')
Copy-Item (Join-Path $repoRoot 'assets\fonts\OFL-NotoSansJP.txt') (Join-Path $licenses 'NotoSansJP-OFL-1.1.txt')
Copy-Item (Join-Path $repoRoot 'crates\nostyra-psp\src\atrac3plus\LICENSE.LGPL-2.1.txt') (Join-Path $licenses 'FFmpeg-LGPL-2.1.txt')
# Bundled data: libretro-database (CC-BY-SA-4.0) and slang-shaders (per-file headers).
Copy-Item (Join-Path $database 'LICENSE') (Join-Path $licenses 'libretro-database-LICENSE.txt')
Copy-Item (Join-Path $database 'SOURCE.txt') (Join-Path $licenses 'libretro-database-SOURCE.txt')
Copy-Item (Join-Path $repoRoot 'third-party\slang-shaders\SOURCE.txt') (Join-Path $licenses 'slang-shaders-SOURCE.txt')
# Generated notices: Rust crates (about.toml / about.hbs), native C/C++ libraries + other
# shipped files (SDL3, glslang, SPIRV-Cross, SQLite, VC++ runtime), npm packages of the UI.
Push-Location $repoRoot
$ErrorActionPreference = 'Continue'
try {
    cargo about generate --locked --fail about.hbs -o (Join-Path $licenses 'THIRD-PARTY-RUST.txt')
    if ($LASTEXITCODE -ne 0) { throw 'cargo about generate failed' }
    node (Join-Path $PSScriptRoot 'generate-npm-notices.mjs') (Join-Path $licenses 'THIRD-PARTY-NPM.txt')
    if ($LASTEXITCODE -ne 0) { throw 'npm notices failed' }
    & (Join-Path $PSScriptRoot 'generate-native-notices.ps1') -OutFile (Join-Path $licenses 'THIRD-PARTY-NATIVE.txt')
} finally {
    Pop-Location
    $ErrorActionPreference = 'Stop'
}
Copy-Item $releaseNotes (Join-Path $stage 'RELEASE-NOTES.md')
Set-Content -Encoding utf8 (Join-Path $stage 'portable.txt') @'
Nostyra portable copy.

This file keeps Nostyra in this folder: your library, saves, save states, downloaded
cores and settings live in the "data" folder next to Nostyra.exe. Copy or move the whole
folder to take everything with you. Delete this file to use %APPDATA%\Nostyra\data instead.

Needs the Microsoft Edge WebView2 Runtime (built into Windows 11 and updated Windows 10):
https://go.microsoft.com/fwlink/p/?LinkId=2124703
'@

$zip = Join-Path $distDir "$name.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $stage -DestinationPath $zip
$size = [math]::Round((Get-Item $zip).Length / 1MB, 1)
Write-Host "Portable zip: $zip ($size MB)"
