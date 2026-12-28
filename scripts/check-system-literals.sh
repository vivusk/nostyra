#!/usr/bin/env bash
# M6 exit-criterion gate: system and core facts live only in crates/system-catalog.
# Prints every non-test line outside it that hard-codes a system/core id ("snes",
# "nes", "gb", "gbc", "gba", "psx", "genesis", "sms", "gg", "sg1000", "snes9x",
# "mesen", "mgba", "pcsx-rearmed", "pcsx_rearmed", "genesis_plus_gx", "n64",
# "mupen64plus-next", "mupen64plus_next", "dreamcast", "flycast", "flycast_libretro",
# "ps2", "pcee2", "pcee2_libretro", "psp", "ppsspp", "ppsspp_libretro", "nds",
# "melonds_ds", "melondsds_libretro",
# "gc", "wii", "dolphin-emu", "dolphin_libretro", "atari2600", "atari7800", "lynx",
# "stella", "prosystem", "handy" (+ "_libretro" stems), our own "nostyra_snes",
# "nostyra_nes", "nostyra_gb", "nostyra_gba", "nostyra_sega", "nostyra_atari",
# "nostyra_lynx", "nostyra_psx", "nostyra_nds", "nostyra_n64",
# "nostyra_dreamcast", "nostyra_psp", "nostyra_gamecube", "nostyra_ps2" (+ "_libretro" stems), and the labels "2600",
# "7800", "Lynx" and the upper-case ones), a Flycast, PCEE2, PPSSPP, melonDS DS,
# Dolphin, Stella, ProSystem or Handy core option ("reicast_*", "pcsx2_*", "ppsspp_*",
# "melonds_*", "dolphin_*", "stella_*", "prosystem_*", "handy_*") or a ROM extension inside a
# string (".sfc", ".nes", ".gb", ".gbc", ".gba", ".z64", ".v64", ".n64", ".md",
# ".gen", ".smd", ".sms", ".gg", ".sg", ".cue", ".bin", ".iso", ".chd", ".pbp", ".m3u", ".gdi", ".cdi",
# ".cso", ".zso", ".nds", ".dsi", ".ids", ".gcm", ".ciso", ".gcz", ".rvz", ".wia", ".wbfs",
# ".dol", ".elf", ".a26", ".a78", ".lnx", ".lyx", ".bll"; ".o" only at the end of a
# string, so "x.org" is no hit). crates/disc-image keeps its extension constants
# dot-less ("cue").
# Exit 1 when something is found.
#
# Scope: crates/**/src/**/*.rs, apps/**/src/**/*.rs, apps/launcher/src/**/*.ts(x).
# Skipped: crates/system-catalog, tests/ dirs, *_tests.rs / *.test.ts(x) files,
# comment lines, and in Rust files every line from the first `#[cfg(test)]` on.
# Same rules as check-system-literals.ps1.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${repo_root}"

# Intentional hits: "<path>" plus the reason, one per line.
ALLOW=(
  "apps/runner/src/achievements_real_core_loader.rs" # test-only module (#[cfg(test)] mod in main.rs)
  "apps/runner/src/runner_real_core_suite.rs" # test-only module (#[cfg(test)] mod in main.rs)
  "crates/disc-image/src/test_gd_images.rs" # test-only fixtures (cfg(test) / feature test-images): Redump and TOSEC track file names
  "crates/rom-identity/src/clrmamepro_dat_parser.rs" # DAT format: libretro NES DAT names headered ROMs *.nes
  "crates/ipc-protocol/src/shared_data_paths.rs" # RTC_FILE_NAME = "rtc.bin": RTC save file name, not a ROM extension
  "crates/cloud-sync/src/token_store_files.rs" # "refresh-token.bin": DPAPI token file name, not a ROM extension
  "apps/launcher/src-tauri/src/commands/netplay_room_flow_fake_api.rs" # test-only module (#[cfg(test)] #[path] mod in netplay_room_flow.rs): fake room API game hint
  "crates/nostyra-sega/src/system.rs" # one core for four consoles: the extension tells it which one a file is for
  "crates/nostyra-nds/src/bios.rs" # "callbacks.bin": our own small ARM program for the BIOS, not a ROM
  "crates/nostyra-dreamcast/src/disc_kit.rs" # test-only module (#[cfg(test)] mod in lib.rs)
  "crates/nostyra-dreamcast/src/libretro_core.rs" # "*.A1.bin": memory card file, not a ROM
  "crates/nostyra-dreamcast/src/vmu.rs" # "*.A1.bin": memory card files, not ROMs
  "crates/nostyra-gamecube/src/wii/messages.rs" # files in the console's own memory, not ROMs
  "crates/nostyra-gamecube/src/wii/saves.rs" # "wii-saves.bin": save file, not a ROM
  "crates/nostyra-ps2/src/boot.rs" # "host:program.elf": the path that a program gets for itself
  "crates/nostyra-ps2/src/services/card/tests.rs" # test-only module: our own test programs
  "crates/nostyra-ps2/src/state/tests.rs" # test-only module: our own test disc
  "apps/launcher/src/lib/cloud-file-labels.ts" # memory-card extensions ("ps2", "gci") / "GC" folder: file labels in cloud conflict dialog
  "apps/launcher/src/lib/whats-new-entries.ts" # What's New: texts for players that name file types
)

pattern='"(nes|snes|snes9x|mesen|SNES|NES|gb|gbc|gba|mgba|GB|GBC|GBA|psx|pcsx-rearmed|pcsx_rearmed|PS1|n64|N64|mupen64plus-next|mupen64plus_next|genesis|sms|gg|sg1000|genesis_plus_gx|MD|SMS|GG|SG|dreamcast|flycast|flycast_libretro|DC|ps2|PS2|pcee2|pcee2_libretro|psp|ppsspp|ppsspp_libretro|PSP|nds|NDS|melonds_ds|melondsds_libretro|gc|GC|wii|Wii|dolphin-emu|dolphin_libretro|atari2600|atari7800|lynx|2600|7800|Lynx|stella|prosystem|handy|nostyra_(snes|nes|gb|gba|sega|atari|lynx|psx|nds|n64|dreamcast|psp|gamecube|ps2)(_libretro)?)"|"reicast_[^"]*"|"pcsx2_[^"]*"|"ppsspp_[^"]*"|"melonds_[^"]*"|"dolphin_[^"]*"|"stella_[^"]*"|"prosystem_[^"]*"|"handy_[^"]*"|"[^"]*\.(sfc|nes|gb|gbc|gba|z64|v64|n64|md|gen|smd|sms|gg|sg|cue|bin|iso|chd|pbp|m3u|gdi|cdi|cso|zso|nds|dsi|ids|gcm|ciso|gcz|rvz|wia|wbfs|dol|elf|a26|a78|lnx|lyx|bll)[^"]*"|"[^"]*\.o"'
found=0
while IFS= read -r file; do
  case "${file}" in
    crates/system-catalog/*|*/tests/*|*_tests.rs|*.test.ts|*.test.tsx|*/node_modules/*) continue ;;
  esac
  skip=0
  for allowed in "${ALLOW[@]}"; do
    [[ "${file}" == "${allowed}" ]] && skip=1
  done
  [[ ${skip} -eq 1 ]] && continue
  # Pattern via the environment: `awk -v` would turn `\.` into "any character".
  hits="$(PAT="${pattern}" awk -v file="${file}" '
    BEGIN { pat = ENVIRON["PAT"] }
    /^[[:space:]]*#\[cfg\(test\)\]/ { exit }
    /^[[:space:]]*(\/\/|\*|\/\*)/ { next }
    # Its name and the files it opens are declared by each of our own cores, as in any libretro core.
    file ~ /^crates\/nostyra-[a-z0-9]+\/src\/libretro_core\.rs$/ && /^[[:space:]]*const EXTENSIONS: &.static CStr = c"[a-z0-9|]+";$/ { next }
    file ~ /^crates\/nostyra-[a-z0-9]+\/src\/libretro_core\.rs$/ && /^[[:space:]]*const NAME: &.static CStr = c"nostyra_[a-z0-9]+";$/ { next }
    $0 ~ pat { printf "%s:%d: %s\n", file, NR, $0 }
  ' "${file}")"
  if [[ -n "${hits}" ]]; then
    echo "${hits}"
    found=1
  fi
done < <(
  {
    find crates apps -path '*/src/*' -name '*.rs' -not -path '*/target/*'
    find apps/launcher/src \( -name '*.ts' -o -name '*.tsx' \)
  } | sort -u
)

if [[ ${found} -ne 0 ]]; then
  echo "error: system/core literals outside crates/system-catalog (see above)" >&2
  exit 1
fi
echo "ok: no system/core literals outside crates/system-catalog"
