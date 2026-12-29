# Writes the licence texts of the native C/C++ libraries compiled into the Nostyra
# executables (vendored inside -sys crates, so cargo-about's crate-level scan misses
# them) and notes for the other files the portable zip and the Windows installer ship.
# Usage: .\scripts\generate-native-notices.ps1 -OutFile <path>\THIRD-PARTY-NATIVE.txt
# Called by build-portable.ps1. Reads crate sources from the cargo registry (Cargo.lock
# versions; run a cargo build or `cargo fetch` first).
param(
    [Parameter(Mandatory = $true)][string]$OutFile
)
$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    $json = cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
} finally {
    Pop-Location
}
$packages = ($json | Out-String | ConvertFrom-Json).packages

function Get-CrateDir([string]$crate) {
    $found = @($packages | Where-Object { $_.name -eq $crate })
    if ($found.Count -ne 1) { throw "expected one '$crate' package in Cargo.lock, found $($found.Count)" }
    return @{ Dir = Split-Path -Parent $found[0].manifest_path; Version = $found[0].version }
}

# Library, linked into, crate holding the source, licence files relative to that crate.
$libraries = @(
    @{ Name = 'SDL3'; Licence = 'Zlib'; Use = 'Nostyra.exe and nostyra-runner.exe (static; window, audio, gamepads)'
       Crate = 'sdl3-src'; Files = @('SDL/LICENSE.txt'); Url = 'https://libsdl.org' },
    @{ Name = 'glslang'; Licence = 'BSD-3-Clause, BSD-2-Clause, MIT, Apache-2.0 and GPL-3.0-or-later WITH Bison-exception-2.2 (see text)'
       Use = 'nostyra-runner (static; shader compiler used by librashader)'
       Crate = 'glslang-sys'; Files = @('native/glslang/LICENSE.txt'); Url = 'https://github.com/KhronosGroup/glslang' },
    @{ Name = 'SPIRV-Cross'; Licence = 'Apache-2.0 (some headers MIT / Khronos free use; docs CC-BY-4.0)'
       Use = 'nostyra-runner (static; shader cross-compiler used by librashader)'
       Crate = 'spirv-cross-sys'; Files = @('native/SPIRV-Cross/LICENSE', 'native/SPIRV-Cross/LICENSES/MIT.txt',
           'native/SPIRV-Cross/LICENSES/LicenseRef-KhronosFreeUse.txt'); Url = 'https://github.com/KhronosGroup/SPIRV-Cross' }
)

$out = New-Object System.Text.StringBuilder
[void]$out.AppendLine(@'
Nostyra - native libraries and other bundled files
==================================================

Native C/C++ libraries compiled into the executables
----------------------------------------------------
SQLite (public domain) - compiled into both executables through the rusqlite / libsqlite3-sys
  crates (bundled amalgamation). The SQLite authors dedicated the code to the public
  domain; no licence text is required. https://sqlite.org/copyright.html
rcheevos (MIT) - compiled into both executables; licence text in rcheevos-MIT.txt.
'@)
foreach ($lib in $libraries) {
    $crate = Get-CrateDir $lib.Crate
    [void]$out.AppendLine('=' * 80)
    [void]$out.AppendLine("$($lib.Name) - $($lib.Licence)")
    [void]$out.AppendLine("Used in: $($lib.Use)")
    [void]$out.AppendLine("Source: $($lib.Url) (as vendored in the $($lib.Crate) $($crate.Version) crate)")
    foreach ($file in $lib.Files) {
        $path = Join-Path $crate.Dir $file
        if (-not (Test-Path $path)) { throw "licence file missing: $path" }
        [void]$out.AppendLine('-' * 80)
        [void]$out.AppendLine((Get-Content -Raw -Encoding utf8 $path).TrimEnd())
    }
    [void]$out.AppendLine()
}
[void]$out.AppendLine(@'
================================================================================
Other files in this folder
--------------------------
vcruntime140.dll, vcruntime140_1.dll, msvcp140.dll - Microsoft Visual C++ runtime,
  Copyright (c) Microsoft Corporation. Redistributable files shipped unmodified under
  the Visual Studio redistribution terms ("Distributable Code"); they are not covered
  by Nostyra's licence. https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files
libretro-database\ - No-Intro / Redump DATs and metadat files compiled by
  libretro-database, CC-BY-SA-4.0: see libretro-database-LICENSE.txt and
  libretro-database-SOURCE.txt (source commit; the PlayStation metadat file has its
  long description lines removed). https://github.com/libretro/libretro-database
shaders\ - CRT / LCD presets from libretro/slang-shaders, unmodified, each file keeps
  its licence header (GPL / GPL-2.0-or-later / public domain): see
  slang-shaders-SOURCE.txt. https://github.com/libretro/slang-shaders
Noto Sans fonts (embedded in nostyra-runner.exe, nostyra_psp_libretro.dll and
  nostyra_gamecube_libretro.dll) - SIL OFL-1.1:
  NotoSans-OFL-1.1.txt.
Japanese letters (in the same two cores), a modified version of Noto Sans JP,
  Copyright (c) 2014-2021 Adobe (http://www.adobe.com/) - SIL OFL-1.1: NotoSansJP-OFL-1.1.txt.
  https://github.com/notofonts/noto-cjk
ATRAC3+ decoder (in nostyra_psp_libretro.dll), ported to Rust from FFmpeg n8.0,
  Copyright (c) 2006-2013 Maxim Poliakovski, Copyright (c) 2006-2008 Benjamin Larsson -
  LGPL-2.1-or-later: FFmpeg-LGPL-2.1.txt. Source: crates/nostyra-psp/src/atrac3plus.
  https://ffmpeg.org
Third-party Rust crates: THIRD-PARTY-RUST.txt. Launcher web UI (npm packages):
  THIRD-PARTY-NPM.txt.
nostyra_*_libretro.dll - Nostyra's own emulator cores, part of Nostyra
  (GPL-3.0-or-later): see Nostyra-GPL-3.0.txt.
No other emulator core (such as Snes9x or Genesis Plus GX) is included: those are
downloaded from the libretro buildbot on first use, each under its own licence. Core
system files, BIOS files and games are not included either.
'@)

# setup.exe / uninstall.exe. The MIT text is the one of the Tauri CLI that builds them.
$tauriLicence = Join-Path $repoRoot 'apps\launcher\node_modules\@tauri-apps\cli\LICENSE-MIT'
if (-not (Test-Path $tauriLicence)) { throw "licence file missing: $tauriLicence (run npm ci in apps\launcher)" }
[void]$out.AppendLine(@'
================================================================================
Windows installer only (setup.exe / uninstall.exe)
--------------------------------------------------
Tauri NSIS installer template (modified) and the nsis_tauri_utils plugin - Apache-2.0 OR MIT.
  https://github.com/tauri-apps/tauri  https://github.com/tauri-apps/nsis-tauri-utils
  nsis_tauri_utils: Copyright (c) 2019 - 2022 Tauri Programme within The Commons
  Conservancy, under the same MIT terms as the template:
'@)
[void]$out.AppendLine('-' * 80)
[void]$out.AppendLine((Get-Content -Raw -Encoding utf8 $tauriLicence).TrimEnd())
[void]$out.AppendLine('-' * 80)
[void]$out.AppendLine(@'
NSIS (Nullsoft Scriptable Install System), Copyright (C) 1999-2026 Contributors -
  zlib/libpng licence; its LZMA compression module: Common Public License 1.0, with an
  exception that permits linking. Used unmodified. https://nsis.sourceforge.io/License
'@)

$dir = Split-Path -Parent $OutFile
if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Force $dir | Out-Null }
[System.IO.File]::WriteAllText($OutFile, $out.ToString(), (New-Object System.Text.UTF8Encoding $false))
Write-Host "Native notices: $OutFile"
