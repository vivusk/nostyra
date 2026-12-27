# Sourced by the release scripts and their tests. A list names a file, then a text that a
# complete one contains.

# The licence texts of a released phone app (Settings → App → About → Open-source licences).
MOBILE_LICENCE_FILES='
NOTICE.txt|Nostyra cores
LICENSE-Nostyra.txt|GNU GENERAL PUBLIC LICENSE
LICENSE-NotoSans.txt|SIL OPEN FONT LICENSE
LICENSE-NotoSansJP.txt|2014-2021 Adobe
LICENSE-FFmpeg.txt|GNU LESSER GENERAL PUBLIC LICENSE
LICENSE-rcheevos.txt|MIT License
LICENSE-libretro-database.txt|Attribution-ShareAlike 4.0
LICENSE-slang-shaders.txt|https://github.com/libretro/slang-shaders
THIRD-PARTY-RUST.txt|- tauri
THIRD-PARTY-NPM.txt|react-dom
'

# Fails unless the folder $2 holds every licence text of the list $1.
check_licence_files() {
    local file text missing=0
    while IFS='|' read -r file text; do
        [ -n "$file" ] || continue
        if [ ! -s "$2/$file" ]; then
            echo "  ✗ licence file missing or empty: $file" >&2
            missing=1
        elif ! grep -Fq -- "$text" "$2/$file"; then
            echo "  ✗ $file does not contain '$text'" >&2
            missing=1
        fi
    done <<< "$1"
    return "$missing"
}

# The same for an APK, or for an AAB with $2 = base/assets.
check_android_licences() {
    local folder=${2:-assets} unpacked status=0
    unpacked=$(mktemp -d) || return 1
    unzip -q "$1" "$folder/NOTICE.txt" "$folder/LICENSE-*.txt" "$folder/THIRD-PARTY-*.txt" -d "$unpacked" || status=1
    [ "$status" -ne 0 ] || check_licence_files "$MOBILE_LICENCE_FILES" "$unpacked/$folder" || status=1
    rm -rf "$unpacked"
    return "$status"
}
