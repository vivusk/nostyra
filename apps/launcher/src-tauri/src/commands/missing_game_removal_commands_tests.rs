//! Game deletion against scratch ROM and data folders.

use std::io::Write;
use std::path::{Path, PathBuf};

use storage_db::{ArtworkRecord, ArtworkStatus, ScannedGame};

use super::*;

fn scratch(name: &str) -> tempfile::TempDir {
    let prefix = format!("nostyra-remove-missing-{name}-");
    tempfile::Builder::new().prefix(&prefix).tempdir().unwrap()
}

fn touch(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"x").unwrap();
}

const SHA1: &str = "6b47bb75d16514b6a476aa0c73a683a2a4c18765";
const ROM_FIXTURE: &[u8] = include_bytes!("../../../../../test-assets/roms/nostyra-test.sfc");
struct Library {
    _temp: tempfile::TempDir,
    conn: Connection,
    roms: PathBuf,
    paths: AppPaths,
}

impl Library {
    fn new() -> Self {
        let temp = scratch("present");
        let roms = temp.path().join("roms");
        std::fs::create_dir(&roms).unwrap();
        let data_root = temp.path().join("data");
        let conn = storage_db::open_in_memory_database().unwrap();
        storage_db::add_library_folder(&conn, roms.to_str().unwrap(), 1).unwrap();
        Self {
            _temp: temp,
            conn,
            roms,
            paths: AppPaths {
                artwork_dir: data_root.join("artwork"),
                cores_dir: data_root.join("cores"),
                runner: data_root.join("runner"),
                data_root,
            },
        }
    }

    fn add(&mut self, path: &Path, platform: &str, sha1: &str) -> Game {
        let rom_path = path.to_str().unwrap();
        storage_db::upsert_scanned_batch(
            &mut self.conn,
            &[ScannedGame {
                platform_id: platform.into(),
                folder_id: 1,
                rom_path: rom_path.into(),
                file_size: 1,
                file_mtime_ns: 0,
                crc32: "01234567".into(),
                sha1: sha1.into(),
                title: "Game".into(),
                region: None,
                dat_name: None,
                metadata: None,
                serial: None,
            }],
            1,
        )
        .unwrap();
        let id = storage_db::find_game_id_by_rom_path(&self.conn, rom_path)
            .unwrap()
            .unwrap();
        storage_db::get_game(&self.conn, id).unwrap().unwrap()
    }

    fn delete(&self, game: &Game, delete_saves: bool, preview: &[String]) -> CommandResult<bool> {
        remove_game(
            &self.conn,
            &self.paths,
            game,
            &[game.id],
            &Removal::Delete {
                delete_saves,
                expected_rom_paths: preview,
            },
        )
    }
}

#[test]
fn deletes_present_rom_config_art_and_row_with_optional_saves() {
    for delete_saves in [false, true] {
        let mut library = Library::new();
        let rom = library.roms.join("original.sfc");
        std::fs::write(&rom, ROM_FIXTURE).unwrap();
        let roms = library.roms.clone();
        let discover =
            || game_library::discover_rom_files(&roms, &system_catalog::ALL_SYSTEMS).files;
        assert_eq!(discover().len(), 1);
        let game = library.add(&rom, "snes", SHA1);
        let root = library.paths.data_root.clone();
        let saves = ipc_protocol::saves_dir_for_game(&root, "snes", &rom, SHA1);
        let config = ipc_protocol::game_config_path_for_game(&root, "snes", &rom, SHA1);
        let unit = cloud_sync::SyncUnit::game("snes", SHA1, saves.clone()).unwrap();
        let base = cloud_sync::BaseManifestStore::new(&root, "account").path_for(&unit);
        let art = library.paths.artwork_dir.join("cover.jpg");
        let legacy_save = root.join("saves/snes/original/save.srm");
        for path in [
            &saves.join("save.srm"),
            &saves.join("web-auto.state"),
            &legacy_save,
            &config,
            &base,
            &art,
        ] {
            touch(path);
        }
        storage_db::upsert_artwork(
            &library.conn,
            &ArtworkRecord {
                game_id: game.id,
                kind: "cover".into(),
                status: ArtworkStatus::Cached,
                local_path: Some("cover.jpg".into()),
                source: "test".into(),
                source_name: None,
                checked_at: 1,
            },
        )
        .unwrap();

        let preview = rom_paths(&library.conn, &game).unwrap().preview().unwrap();
        assert!(library.delete(&game, delete_saves, &preview).unwrap());
        assert!(!rom.exists() && !art.exists() && !config.exists());
        assert!(discover().is_empty());
        assert!(legacy_save.exists());
        assert!(storage_db::get_game(&library.conn, game.id)
            .unwrap()
            .is_none());
        assert!(storage_db::get_artwork(&library.conn, game.id)
            .unwrap()
            .is_empty());
        assert_eq!(saves.exists(), !delete_saves);
        assert_eq!(base.exists(), !delete_saves);

        if !delete_saves {
            let moved = library.roms.join("re-added.sfc");
            std::fs::write(&moved, ROM_FIXTURE).unwrap();
            library.add(&moved, "snes", SHA1);
            assert_eq!(
                ipc_protocol::saves_dir_for_game(&root, "snes", &moved, SHA1),
                saves
            );
        }
    }
}

#[test]
fn removes_an_already_missing_rom_and_keeps_saves_by_default() {
    let mut library = Library::new();
    let path = library.roms.join("missing.sfc");
    let game = library.add(&path, "snes", SHA1);
    storage_db::mark_missing_paths(&mut library.conn, std::slice::from_ref(&game.rom_path))
        .unwrap();
    let game = storage_db::get_game(&library.conn, game.id)
        .unwrap()
        .unwrap();
    let save = ipc_protocol::saves_dir_for_game(&library.paths.data_root, "snes", &path, SHA1)
        .join("save.srm");
    touch(&save);
    let preview = rom_paths(&library.conn, &game).unwrap().preview().unwrap();
    assert_eq!(preview, std::slice::from_ref(&game.rom_path));
    assert!(library.delete(&game, false, &preview).unwrap());
    assert!(save.exists());
}

#[test]
fn removes_the_game_folder_after_its_last_rom_is_deleted() {
    let mut library = Library::new();
    let collection = library.roms.join("collection");
    let folder = collection.join("game");
    let disc_one = folder.join("part-one.sfc");
    let disc_two = folder.join("part-two.sfc");
    touch(&disc_one);
    touch(&disc_two);
    let first = library.add(&disc_one, "snes", SHA1);
    let last = library.add(&disc_two, "snes", SHA1);

    assert!(library
        .delete(&first, false, std::slice::from_ref(&first.rom_path))
        .unwrap());
    assert!(disc_two.is_file());
    assert!(library
        .delete(&last, false, std::slice::from_ref(&last.rom_path))
        .unwrap());
    assert!(!folder.exists());
    assert!(collection.is_dir());
}

#[test]
fn keeps_registered_folders_and_folders_with_other_files() {
    let mut library = Library::new();
    let folder = library.roms.join("game");
    let registered = library.roms.join("registered");
    let artwork = folder.join("manual.pdf");
    let rom_with_artwork = folder.join("game.sfc");
    let rom_in_root = library.roms.join("root.sfc");
    let rom_in_registered = registered.join("registered.sfc");
    for path in [
        &artwork,
        &rom_with_artwork,
        &rom_in_root,
        &rom_in_registered,
    ] {
        touch(path);
    }
    storage_db::add_library_folder(&library.conn, registered.to_str().unwrap(), 2).unwrap();
    for rom in [&rom_with_artwork, &rom_in_root, &rom_in_registered] {
        let game = library.add(rom, "snes", SHA1);
        assert!(library
            .delete(&game, false, std::slice::from_ref(&game.rom_path))
            .unwrap());
    }
    assert!(registered.is_dir() && library.roms.is_dir() && artwork.is_file());
}

#[test]
fn deletes_one_copy_and_keeps_the_shared_config_and_save() {
    let mut library = Library::new();
    let rom = library.roms.join("original.sfc");
    let copy = library.roms.join("copy.sfc");
    touch(&rom);
    touch(&copy);
    let game = library.add(&rom, "snes", SHA1);
    let other = library.add(&copy, "snes", SHA1);
    let root = &library.paths.data_root;
    let save = ipc_protocol::saves_dir_for_game(root, "snes", &rom, SHA1).join("save.srm");
    let config = ipc_protocol::game_config_path_for_game(root, "snes", &rom, SHA1);
    touch(&save);
    touch(&config);
    assert!(library
        .delete(&game, true, std::slice::from_ref(&game.rom_path))
        .unwrap());
    assert!(!rom.exists() && copy.exists() && save.exists() && config.exists());
    assert!(storage_db::get_game(&library.conn, other.id)
        .unwrap()
        .is_some());
}

#[test]
fn data_delete_failure_keeps_row_and_retry_works_after_rom_is_gone() {
    let mut library = Library::new();
    let rom = library.roms.join("game.sfc");
    touch(&rom);
    let game = library.add(&rom, "snes", SHA1);
    let config =
        ipc_protocol::game_config_path_for_game(&library.paths.data_root, "snes", &rom, SHA1);
    std::fs::create_dir_all(&config).unwrap();
    let preview = [game.rom_path.clone()];
    assert!(library.delete(&game, false, &preview).is_err());
    assert!(!rom.exists());
    assert!(storage_db::get_game(&library.conn, game.id)
        .unwrap()
        .is_some());
    std::fs::remove_dir(&config).unwrap();
    assert!(library.delete(&game, false, &preview).unwrap());
}

#[test]
fn refuses_zip_with_multiple_files_but_deletes_one_file_archive() {
    let mut library = Library::new();
    let rom = library.roms.join("game.zip");
    let write_zip = |entries: &[&str]| {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&rom).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.add_directory("games/", options).unwrap();
        for name in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(ROM_FIXTURE).unwrap();
        }
        zip.finish().unwrap();
    };
    write_zip(&["games/game.sfc", "readme.txt"]);
    let game = library.add(&rom, "snes", SHA1);
    assert!(rom_paths(&library.conn, &game).is_err());
    assert!(library
        .delete(&game, true, std::slice::from_ref(&game.rom_path))
        .is_err());
    assert!(
        rom.exists()
            && storage_db::get_game(&library.conn, game.id)
                .unwrap()
                .is_some()
    );

    write_zip(&["readme.txt"]);
    assert!(rom_paths(&library.conn, &game).is_err());
    write_zip(&["games/game.sfc"]);
    assert!(library
        .delete(&game, true, std::slice::from_ref(&game.rom_path))
        .unwrap());
    assert!(!rom.exists());
}

#[test]
fn rom_delete_failure_keeps_row_and_config() {
    let mut library = Library::new();
    let rom = library.roms.join("game.sfc");
    touch(&rom);
    let game = library.add(&rom, "snes", SHA1);
    let config =
        ipc_protocol::game_config_path_for_game(&library.paths.data_root, "snes", &rom, SHA1);
    touch(&config);
    let preview = rom_paths(&library.conn, &game).unwrap().preview().unwrap();
    std::fs::remove_file(&rom).unwrap();
    std::fs::create_dir(&rom).unwrap();
    assert!(library.delete(&game, false, &preview).is_err());
    assert!(rom.is_dir() && config.exists());
    assert!(storage_db::get_game(&library.conn, game.id)
        .unwrap()
        .is_some());
}

#[test]
fn playlist_removes_confirmed_discs_and_tracks_and_keeps_shared_or_external_files() {
    let mut library = Library::new();
    let playlist = library.roms.join("game.m3u");
    let cue = library.roms.join("disc.cue");
    let track = library.roms.join("track.bin");
    let shared = library.roms.join("shared.chd");
    let external = library._temp.path().join("external.chd");
    let later = library.roms.join("later.chd");
    for path in [&track, &shared, &external, &later] {
        touch(path);
    }
    std::fs::write(
        &cue,
        "FILE track.bin BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let original = "disc.cue\nshared.chd\n../external.chd\n";
    std::fs::write(&playlist, original).unwrap();
    let game = library.add(&playlist, "psx", SHA1);
    library.add(&shared, "psx", "671ad88dfa06025505f4102e60ff4e4c3da12b31");
    let preview = rom_paths(&library.conn, &game).unwrap().preview().unwrap();
    assert_eq!(
        preview,
        [&playlist, &track, &cue].map(|path| path.to_str().unwrap())
    );

    std::fs::write(&playlist, format!("{original}later.chd\n")).unwrap();
    assert!(library.delete(&game, false, &preview).is_err());
    assert!(later.exists() && playlist.exists() && track.exists());

    std::fs::write(&playlist, original).unwrap();
    assert!(library.delete(&game, false, &preview).unwrap());
    assert!(!playlist.exists() && !track.exists() && !cue.exists());
    assert!(shared.exists() && external.exists() && later.exists());
}
