//! Large games are listed by what their header says; their hashes come after the scan. Both
//! steps together give exactly the rows of a scan that reads everything at once.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

mod common;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use common::TempLibrary;
use game_library::{
    hash_file_streaming, read_game_hashes, scan_library_with_options, DatEntry, DatIndex,
    HashesRead, MetadataIndex, ScanOptions, ScanSummary, SystemCatalog, SystemCatalogs,
};
use storage_db::{list_games, unhashed_games, Game, GameListQuery};

const FILES: [&str; 9] = [
    "nostyra-test-psp.iso",
    "nostyra-test-psp.cso",
    "nostyra-test-psx.cue",
    "nostyra-test-psx.bin",
    "nostyra-test-dc.gdi",
    "nostyra-test-dc (Track 1).bin",
    "nostyra-test-dc (Track 2).raw",
    "nostyra-test-dc (Track 3).bin",
    "nostyra-test.nds",
];
const GAMES: usize = 5;

fn asset(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test-assets/roms")
        .join(name)
}

fn library(tag: &str) -> TempLibrary {
    let lib = TempLibrary::new(tag);
    for file in FILES {
        lib.write(file, &std::fs::read(asset(file)).unwrap());
    }
    lib
}

/// The PSP game is known by its hash, so its title comes from the DAT.
fn catalogs() -> SystemCatalogs {
    let iso = hash_file_streaming(&asset("nostyra-test-psp.iso")).unwrap();
    let dat = DatIndex::from_entries(vec![DatEntry {
        name: "Test Quest (USA)".into(),
        region: None,
        size: iso.size,
        crc32: iso.crc32.clone(),
        metadata_crc32: iso.crc32,
        serial: Some("NSTY-00001".into()),
        sha1: Some(iso.sha1),
    }]);
    let metadata = MetadataIndex::empty();
    SystemCatalogs::from_loaded([("psp", SystemCatalog { dat, metadata })])
}

fn scan(lib: &TempLibrary, catalogs: &SystemCatalogs, hash_later_above: u64) -> ScanSummary {
    scan_library_with_options(
        &lib.db,
        std::slice::from_ref(&lib.folder),
        catalogs,
        10,
        &|_| {},
        &AtomicBool::new(false),
        ScanOptions {
            hash_later_above,
            ..ScanOptions::default()
        },
    )
    .unwrap()
}

fn rows(lib: &TempLibrary) -> Vec<Game> {
    let mut rows = list_games(&lib.db.lock().unwrap(), &GameListQuery::default()).unwrap();
    rows.sort_by(|a, b| a.rom_path.cmp(&b.rom_path));
    rows
}

#[test]
fn two_steps_give_the_rows_of_one() {
    let catalogs = catalogs();
    let (lib, usual) = (library("two-steps"), library("one-step"));
    assert_eq!(scan(&usual, &catalogs, u64::MAX).added, GAMES);
    assert_eq!(scan(&lib, &catalogs, 0).added, GAMES);

    let listed = rows(&lib);
    assert_eq!(listed.len(), GAMES);
    assert!(listed.iter().all(|game| game.sha1.is_empty()));
    let psp = |rows: &[Game]| {
        let iso = rows.iter().find(|game| game.rom_path.ends_with("psp.iso"));
        iso.unwrap().clone()
    };
    // Known by its serial, so the name is there for the cover; the title may still change.
    let first = psp(&listed);
    assert_eq!(first.dat_name.as_deref(), Some("Test Quest (USA)"));
    assert_eq!(first.title, "nostyra-test-psp");

    // Another scan before the hashes are read changes nothing.
    assert_eq!(scan(&lib, &catalogs, 0).unchanged, GAMES);
    lib.read_hashes(&catalogs);
    assert_eq!(psp(&rows(&lib)).title, "Test Quest");
    for (two, one) in rows(&lib).iter().zip(rows(&usual)) {
        let same = |game: &Game| {
            (
                game.sha1.clone(),
                game.crc32.clone(),
                game.title.clone(),
                game.dat_name.clone(),
                game.serial.clone(),
                game.platform_id.clone(),
            )
        };
        assert_eq!(same(two), same(&one), "{}", two.rom_path);
    }
    assert!(unhashed_games(&lib.db.lock().unwrap()).unwrap().is_empty());
}

/// The whole library copied to another place, as to an external drive.
#[test]
fn a_library_that_moved_is_not_read_again() {
    let catalogs = catalogs();
    let lib = library("moved");
    scan(&lib, &catalogs, 0);
    lib.read_hashes(&catalogs);
    let before = rows(&lib);
    std::fs::rename(lib.roms(), lib.root.join("before")).unwrap();
    std::fs::create_dir_all(lib.roms()).unwrap();
    std::fs::rename(lib.root.join("before"), lib.roms().join("Games")).unwrap();

    let moved = scan(&lib, &catalogs, 0);
    assert_eq!((moved.relinked, moved.added), (GAMES, 0));
    assert!(unhashed_games(&lib.db.lock().unwrap()).unwrap().is_empty());
    let after = rows(&lib);
    for (old, new) in before.iter().zip(after) {
        assert_eq!((old.id, &old.sha1), (new.id, &new.sha1));
    }
}

#[test]
fn reading_stops_when_asked_and_reports_a_lost_file() {
    let catalogs = SystemCatalogs::new(None);
    let lib = library("stopped");
    scan(&lib, &catalogs, 0);
    let game = unhashed_games(&lib.db.lock().unwrap()).unwrap().remove(0);
    let read =
        |goes_on: bool| read_game_hashes(&lib.db, &catalogs, &game, 11, &|_, _| goes_on).unwrap();
    assert_eq!(read(false), HashesRead::Stopped);
    std::fs::remove_file(&game.rom_path).unwrap();
    assert!(matches!(read(true), HashesRead::Failed(_)));
    assert_eq!(
        unhashed_games(&lib.db.lock().unwrap()).unwrap().len(),
        GAMES
    );
}

/// Earlier versions listed the `._` files of systems without a header to check as games.
#[test]
fn a_mac_sidecar_that_was_listed_as_a_game_goes_missing() {
    let catalogs = SystemCatalogs::new(None);
    let lib = TempLibrary::new("sidecar");
    let game = lib.write("Game.a26", &common::fake_rom(4096, 1));
    scan(&lib, &catalogs, u64::MAX);
    let sidecar = lib.write("._Game.a26", &[0; 4096]);
    lib.db
        .lock()
        .unwrap()
        .execute(
            "UPDATE games SET rom_path = ?1",
            [sidecar.to_str().unwrap()],
        )
        .unwrap();
    let summary = scan(&lib, &catalogs, u64::MAX);
    assert_eq!((summary.missing, summary.failures.len()), (1, 0));
    // The real game takes the row over, or stands beside it; the sidecar is gone either way.
    let shown: Vec<_> = rows(&lib).into_iter().filter(|g| !g.missing).collect();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].rom_path, game.to_str().unwrap());
}
