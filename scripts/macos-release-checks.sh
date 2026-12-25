# Sourced by release-macos.sh and by its test.

# The licence texts of Nostyra.app (generate-macos-notices.sh): file, then a text that a
# complete one contains.
MACOS_LICENCE_FILES='
Nostyra-GPL-3.0.txt|GNU GENERAL PUBLIC LICENSE
rcheevos-MIT.txt|MIT License
NotoSans-OFL-1.1.txt|SIL OPEN FONT LICENSE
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
THIRD-PARTY-NPM.txt|react-dom
'

# Fails unless the folder $1 holds every licence text.
check_macos_licences() {
    local file text missing=0
    while IFS='|' read -r file text; do
        [ -n "$file" ] || continue
        if [ ! -s "$1/$file" ]; then
            echo "  ✗ licence file missing or empty: $file" >&2
            missing=1
        elif ! grep -Fq -- "$text" "$1/$file"; then
            echo "  ✗ $file does not contain '$text'" >&2
            missing=1
        fi
    done <<< "$MACOS_LICENCE_FILES"
    return "$missing"
}
