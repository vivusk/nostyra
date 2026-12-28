//! Games that are listed before their hashes are known.
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

mod common;

use common::{db_with_folder, play, scanned};
use storage_db::{
    complete_unhashed_game, find_game_id_by_rom_path, game_play_stats, get_game,
    list_unhashed_games, mark_missing_paths, remove_library_folder, set_favorite, unhashed_games,
    upsert_scanned_batch, Connection, Game, RelinkedGame, ScannedGame,
};

fn path(file: &str) -> String {
    format!("E:/ROMs/SNES/{file}")
}

fn row(conn: &Connection, file: &str) -> Game {
    let id = find_game_id_by_rom_path(conn, &path(file))
        .unwrap()
        .unwrap();
    get_game(conn, id).unwrap().unwrap()
}

/// `file` with a serial, played and a favourite, then gone from the disk.
fn gone(conn: &mut Connection, folder: i64, file: &str, sha1: &str) -> i64 {
    let game = ScannedGame {
        serial: Some("ULUS-10041".into()),
        ..scanned(folder, file, sha1, "Alpha", true)
    };
    upsert_scanned_batch(conn, &[game], 1).unwrap();
    let id = row(conn, file).id;
    play(conn, file, 100, 600);
    set_favorite(conn, id, true).unwrap();
    mark_missing_paths(conn, &[path(file)]).unwrap();
    id
}

fn unhashed(folder: i64, file: &str) -> ScannedGame {
    ScannedGame {
        serial: Some("ULUS-10041".into()),
        ..scanned(folder, file, "", "Alpha", true)
    }
}

#[test]
fn a_new_game_waits_for_its_hashes() {
    let (mut conn, folder) = db_with_folder();
    let game = unhashed(folder, "a.iso");
    let listed = list_unhashed_games(&mut conn, std::slice::from_ref(&game), 1).unwrap();
    assert_eq!(listed.inserted, 1);
    let waiting = unhashed_games(&conn).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(row(&conn, "a.iso").sha1, "");

    let whole = scanned(folder, "a.iso", "AAA", "Alpha", true);
    let done = complete_unhashed_game(&mut conn, &waiting[0], &whole, 2).unwrap();
    assert_eq!(done.unwrap().updated, 1);
    assert_eq!(row(&conn, "a.iso").sha1, "AAA");
    assert!(unhashed_games(&conn).unwrap().is_empty());
    // Read twice at the same time: the second result is of no use.
    let again = complete_unhashed_game(&mut conn, &waiting[0], &whole, 3).unwrap();
    assert_eq!(again, None);
}

/// Copied to another drive: nothing is read again, and everything is still there.
#[test]
fn a_moved_file_is_known_by_name_size_time_and_serial() {
    let (mut conn, folder) = db_with_folder();
    let id = gone(&mut conn, folder, "old/a.iso", "AAA");
    let mut moved = unhashed(folder, "new/a.iso");
    moved.file_mtime_ns += 1_000_000_000;
    let listed = list_unhashed_games(&mut conn, &[moved], 2).unwrap();
    let relinked = RelinkedGame {
        game_id: id,
        platform_id: "snes".into(),
        old_rom_path: path("old/a.iso"),
        new_rom_path: path("new/a.iso"),
    };
    assert_eq!((listed.inserted, listed.relinked), (0, vec![relinked]));
    let game = row(&conn, "new/a.iso");
    assert_eq!(
        (game.id, game.sha1.as_str(), game.missing),
        (id, "AAA", false)
    );
    assert!(unhashed_games(&conn).unwrap().is_empty());
}

#[test]
fn another_file_is_not_taken_for_a_moved_one() {
    let changes: [fn(&mut ScannedGame); 5] = [
        |game| game.rom_path = path("new/b.iso"),
        |game| game.file_size += 1,
        |game| game.file_mtime_ns += 3_000_000_000,
        |game| game.serial = None,
        |game| game.platform_id = "nes".into(),
    ];
    for change in changes {
        let (mut conn, folder) = db_with_folder();
        gone(&mut conn, folder, "old/a.iso", "AAA");
        let mut game = unhashed(folder, "new/a.iso");
        change(&mut game);
        let listed = list_unhashed_games(&mut conn, &[game], 2).unwrap();
        assert_eq!((listed.inserted, listed.relinked.len()), (1, 0));
    }
    // Two missing games fit: the hashes have to tell.
    let (mut conn, folder) = db_with_folder();
    gone(&mut conn, folder, "one/a.iso", "AAA");
    gone(&mut conn, folder, "two/a.iso", "BBB");
    let game = unhashed(folder, "new/a.iso");
    assert_eq!(
        list_unhashed_games(&mut conn, &[game], 2).unwrap().inserted,
        1
    );
}

/// Renamed: only the hashes show that it is the game of before. The listed row keeps its id,
/// a page may show it.
#[test]
fn the_hashes_bring_back_what_a_renamed_game_had() {
    let (mut conn, folder) = db_with_folder();
    let old = gone(&mut conn, folder, "a.iso", "AAA");
    list_unhashed_games(&mut conn, &[unhashed(folder, "renamed.iso")], 50).unwrap();
    let waiting = unhashed_games(&conn).unwrap().remove(0);
    assert_ne!(waiting.id, old);

    let whole = scanned(folder, "renamed.iso", "AAA", "Alpha", true);
    let done = complete_unhashed_game(&mut conn, &waiting, &whole, 51).unwrap();
    let relinked = done.unwrap().relinked;
    assert_eq!(relinked[0].old_rom_path, path("a.iso"));
    assert_eq!(relinked[0].game_id, waiting.id);
    let game = row(&conn, "renamed.iso");
    assert_eq!(
        (game.id, game.favorite, game.added_at),
        (waiting.id, true, 1)
    );
    let stats = game_play_stats(&conn, waiting.id).unwrap();
    assert_eq!(stats.total_play_s, 600);
    assert!(get_game(&conn, old).unwrap().is_none());
}

#[test]
fn a_folder_that_is_added_again_keeps_the_hashes() {
    let (mut conn, folder) = db_with_folder();
    let whole = scanned(folder, "a.iso", "AAA", "Alpha", true);
    upsert_scanned_batch(&mut conn, &[whole], 1).unwrap();
    remove_library_folder(&mut conn, folder).unwrap();
    let again = storage_db::add_library_folder(&conn, "E:/ROMs/SNES", 2).unwrap();
    let mut game = scanned(again.id, "a.iso", "", "Alpha", true);
    let listed = list_unhashed_games(&mut conn, std::slice::from_ref(&game), 3).unwrap();
    assert_eq!(listed.updated, 1);
    let shown = row(&conn, "a.iso");
    assert_eq!((shown.sha1.as_str(), shown.missing), ("AAA", false));
    assert_eq!(shown.folder_id, Some(again.id));

    // The file has changed: what was known of it no longer counts.
    game.file_size += 1;
    list_unhashed_games(&mut conn, &[game], 4).unwrap();
    assert_eq!(row(&conn, "a.iso").sha1, "");
}

/// No hash is no match: a game that vanished before it was read is not the next new one.
#[test]
fn games_without_hashes_are_never_taken_for_each_other() {
    let (mut conn, folder) = db_with_folder();
    list_unhashed_games(&mut conn, &[unhashed(folder, "a.iso")], 1).unwrap();
    mark_missing_paths(&mut conn, &[path("a.iso")]).unwrap();
    let listed = list_unhashed_games(&mut conn, &[unhashed(folder, "b.iso")], 2).unwrap();
    assert_eq!((listed.inserted, listed.relinked.len()), (1, 0));
}
