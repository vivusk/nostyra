//! Folder walk over every registry system: files get their system from content,
//! never from folder names.
#![allow(clippy::unwrap_used)] // test code: panics are the failure signal

use std::collections::BTreeMap;

use game_library::discover_rom_files;
use system_catalog::ALL_SYSTEMS;

fn ines() -> Vec<u8> {
    let mut rom = vec![b'N', b'E', b'S', 0x1A, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    rom.resize(16 + 16 * 1024 + 8 * 1024, 0xEA);
    rom
}

#[test]
fn mixed_folder_is_classified_by_content() {
    let temp = tempfile::Builder::new()
        .prefix("nostyra-gl-discover-")
        .tempdir()
        .unwrap();
    let write = |rel: &str, bytes: &[u8]| {
        let path = temp.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    let snes = vec![0u8; 64 * 1024];
    write("SNES/a.sfc", &snes);
    write("NES/b.nes", &ines());
    write("Favorites/c.NES", &ines());
    write("NES/d.sfc", &snes); // an SNES game in a folder named NES
    write("junk.txt", b"not a rom");
    write("bad.nes", &ines()[16..]); // headerless: probe fails
    write("tiny.nes", &ines()[..4096]); // below the NES minimum

    let found = discover_rom_files(temp.path(), &ALL_SYSTEMS);
    let by_name: BTreeMap<String, &str> = found
        .files
        .iter()
        .map(|file| {
            let name = std::path::Path::new(&file.path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            (name, file.system.id)
        })
        .collect();
    let expected: BTreeMap<String, &str> = [
        ("a.sfc", "snes"),
        ("b.nes", "nes"),
        ("c.NES", "nes"),
        ("d.sfc", "snes"),
    ]
    .into_iter()
    .map(|(name, id)| (name.to_string(), id))
    .collect();
    assert_eq!(by_name, expected);
    assert_eq!(found.skipped, 1, "tiny.nes is out of size");
    assert_eq!(found.failures.len(), 1);
    assert!(found.failures[0].path.ends_with("bad.nes"));
    assert_eq!(found.failures[0].reason, "missing iNES header");
}

#[test]
fn walk_restricted_to_some_systems_ignores_the_others() {
    let temp = tempfile::Builder::new()
        .prefix("nostyra-gl-discover-")
        .tempdir()
        .unwrap();
    std::fs::write(temp.path().join("b.nes"), ines()).unwrap();
    std::fs::write(temp.path().join("bad.nes"), &ines()[16..]).unwrap();
    let found = discover_rom_files(temp.path(), &[&system_catalog::SNES]);
    assert!(found.files.is_empty());
    assert_eq!((found.skipped, found.failures.len()), (0, 0));
}

#[test]
fn bundled_test_roms_are_classified_by_content() {
    let roms = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-assets/roms");
    let found = discover_rom_files(&roms, &ALL_SYSTEMS);
    let system_of = |name: &str| {
        found
            .files
            .iter()
            .find(|f| f.path.ends_with(name))
            .map(|f| f.system.id)
    };
    assert_eq!(system_of("nostyra-test.nes"), Some("nes"));
    assert_eq!(system_of("nostyra-test.sfc"), Some("snes"));
    assert_eq!(system_of("nostyra-test.gb"), Some("gb"));
    assert_eq!(system_of("nostyra-test.gbc"), Some("gbc"));
    assert_eq!(system_of("nostyra-test.gba"), Some("gba"));
}

#[test]
fn bare_playstation_bins_are_listed_by_content() {
    use disc_image::test_images::{ps1_sectors, to_iso, to_raw, US_LICENCE};
    let temp = tempfile::Builder::new()
        .prefix("nostyra-gl-discover-psx-")
        .tempdir()
        .unwrap();
    let ps1 = ps1_sectors(Some(US_LICENCE), r"BOOT = cdrom:\SLUS_012.34;1");
    std::fs::write(temp.path().join("Game (USA).bin"), to_raw(&ps1, 2)).unwrap();
    std::fs::write(temp.path().join("Other.iso"), to_iso(&ps1)).unwrap();
    // PS2: same system id, no licence text, `BOOT2` (M18).
    let ps2 = ps1_sectors(None, r"BOOT2 = cdrom0:\SLUS_200.62;1");
    std::fs::write(temp.path().join("ps2.bin"), to_raw(&ps2, 2)).unwrap();
    // Neither: a `PLAYSTATION` volume without licence text or `BOOT2`.
    let neither = ps1_sectors(None, "");
    std::fs::write(temp.path().join("neither.bin"), to_raw(&neither, 2)).unwrap();

    let found = discover_rom_files(temp.path(), &ALL_SYSTEMS);
    let mut rows: Vec<(String, &str)> = found
        .files
        .iter()
        .map(|f| {
            let name = std::path::Path::new(&f.path)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            (name, f.system.id)
        })
        .collect();
    rows.sort();
    assert_eq!(
        rows,
        [
            ("Game (USA).bin".to_string(), "psx"),
            ("Other.iso".to_string(), "psx"),
            ("ps2.bin".to_string(), "ps2"),
        ]
    );
    // The unclaimed `.bin` waits for the Atari DAT lookup of pass B (M17) with the
    // last disc candidate's text (PlayStation 2, M18).
    assert!(found.failures.is_empty(), "{:?}", found.failures);
    assert_eq!(found.dat_pending.len(), 1);
    assert!(found.dat_pending[0].path.ends_with("neither.bin"));
    assert_eq!(
        found.dat_pending[0].reason,
        "not a PlayStation or PlayStation 2 disc"
    );
}

/// macOS leaves `._<name>` beside every downloaded file on an exFAT drive.
#[test]
fn mac_sidecar_files_are_passed_over_in_silence() {
    let temp = tempfile::tempdir().unwrap();
    let names = [
        "a.iso", "a.gba", "a.nds", "a.z64", "a.sfc", "a.cue", "a.bin", "a.gdi", "a.zip",
    ];
    for name in names {
        let mut bytes = vec![0, 5, 0x16, 7, 0, 2, 0, 0];
        bytes.resize(4096, 0);
        std::fs::write(temp.path().join(format!("._{name}")), bytes).unwrap();
    }
    let options = game_library::ScanOptions {
        scan_zip_archives: true,
        ..Default::default()
    };
    let found = game_library::discover_rom_files_with_options(temp.path(), &ALL_SYSTEMS, options);
    assert!(found.files.is_empty() && found.failures.is_empty());
    assert!(found.dat_pending.is_empty());
    assert_eq!(found.skipped, 0);
}
