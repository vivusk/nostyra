# Sourced by release-macos.sh and by its test.
source "$(dirname "${BASH_SOURCE[0]}")/licence-checks.sh"

# The licence texts of Nostyra.app (generate-macos-notices.sh): file, then a text that a
# complete one contains.
MACOS_LICENCE_FILES='
Nostyra-GPL-3.0.txt|GNU GENERAL PUBLIC LICENSE
rcheevos-MIT.txt|MIT License
NotoSans-OFL-1.1.txt|SIL OPEN FONT LICENSE
NotoSansJP-OFL-1.1.txt|2014-2021 Adobe
FFmpeg-LGPL-2.1.txt|GNU LESSER GENERAL PUBLIC LICENSE
libretro-database-LICENSE.txt|Attribution-ShareAlike 4.0
libretro-database-SOURCE.txt|https://github.com/libretro/libretro-database
slang-shaders-SOURCE.txt|https://github.com/libretro/slang-shaders
THIRD-PARTY-RUST.txt|Mozilla Public License Version 2.0
THIRD-PARTY-RUST.txt|- librashader
THIRD-PARTY-RUST.txt|- tauri
THIRD-PARTY-NATIVE.txt|SQLite (public domain)
THIRD-PARTY-NATIVE.txt|SDL3 - Zlib
THIRD-PARTY-NATIVE.txt|glslang - BSD-3-Clause
THIRD-PARTY-NATIVE.txt|SPIRV-Cross - Apache-2.0
THIRD-PARTY-NATIVE.txt|FFmpeg-LGPL-2.1.txt
THIRD-PARTY-NPM.txt|react-dom
'

# Fails unless the folder $1 holds every licence text.
check_macos_licences() {
    check_licence_files "$MACOS_LICENCE_FILES" "$1"
}
