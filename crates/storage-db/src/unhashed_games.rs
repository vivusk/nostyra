//! Games that are listed before their file has been read whole: `games.sha1` is empty until
//! [`complete_unhashed_game`] fills it in. Without a sha1 a game has no save folder or config
//! file of its own, so whoever needs those reads the file first.

use rusqlite::{params, Connection, OptionalExtension};

use crate::domain_types::{RelinkedGame, ScannedGame, UpsertOutcome};
use crate::game_scan_writes::upsert_scanned_in_transaction;
use crate::storage_error::StorageResult;

/// File systems keep modification times with different precision (exFAT 10 ms, FAT 2 s).
const SAME_MTIME_NS: i64 = 2_000_000_000;

/// A listed game whose hashes are still to be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnhashedGame {
    pub id: i64,
    pub platform_id: String,
    pub folder_id: i64,
    pub rom_path: String,
    /// As last scanned.
    pub file_size: i64,
    pub file_mtime_ns: i64,
}

/// Lists `games` (their `sha1` is empty) without their hashes, in one transaction. Per file:
/// 1. a row at the same path whose file is unchanged (its folder was removed and added again)
///    is shown again with the hashes it has;
/// 2. else the one missing game with the same file name, size, time and serial is relinked: the
///    file was moved or copied to another drive, and is not read again;
/// 3. else the row is updated or inserted, and waits for its hashes.
pub fn list_unhashed_games(
    conn: &mut Connection,
    games: &[ScannedGame],
    now: i64,
) -> StorageResult<UpsertOutcome> {
    let tx = conn.transaction()?;
    let mut outcome = UpsertOutcome::default();
    for game in games {
        if restore_unchanged(&tx, game)? {
            outcome.updated += 1;
        } else if let Some(relinked) = relink_moved(&tx, game)? {
            outcome.relinked.push(relinked);
        } else {
            let one = upsert_scanned_in_transaction(&tx, std::slice::from_ref(game), now)?;
            outcome.updated += one.updated;
            outcome.inserted += one.inserted;
        }
    }
    tx.commit()?;
    Ok(outcome)
}

fn restore_unchanged(conn: &Connection, game: &ScannedGame) -> StorageResult<bool> {
    let mut restore = conn.prepare_cached(
        "UPDATE games SET folder_id = ?1, missing = 0
         WHERE rom_path = ?2 AND platform_id = ?3 AND file_size = ?4 AND file_mtime_ns = ?5
           AND sha1 != ''",
    )?;
    let changed = restore.execute(params![
        game.folder_id,
        game.rom_path,
        game.platform_id,
        game.file_size,
        game.file_mtime_ns
    ])?;
    Ok(changed > 0)
}

fn relink_moved(conn: &Connection, game: &ScannedGame) -> StorageResult<Option<RelinkedGame>> {
    let known = conn
        .prepare_cached("SELECT 1 FROM games WHERE rom_path = ?1")?
        .exists(params![game.rom_path])?;
    if known {
        return Ok(None);
    }
    let mut moved: Vec<(i64, String)> = conn
        .prepare_cached(
            "SELECT id, rom_path FROM games
             WHERE missing = 1 AND platform_id = ?1 AND file_size = ?2
               AND ABS(file_mtime_ns - ?3) <= ?4 AND serial IS ?5 AND sha1 != ''",
        )?
        .query_map(
            params![
                game.platform_id,
                game.file_size,
                game.file_mtime_ns,
                SAME_MTIME_NS,
                game.serial
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?
        .collect::<Result<_, _>>()?;
    moved.retain(|(_, path): &(i64, String)| file_name(path) == file_name(&game.rom_path));
    // Two that fit (both discs of a game, each called `disc.gdi`): only the hashes can tell.
    let [(game_id, old_rom_path)] = &moved[..] else {
        return Ok(None);
    };
    conn.prepare_cached(
        "UPDATE games SET rom_path = ?1, folder_id = ?2, file_mtime_ns = ?3, missing = 0
         WHERE id = ?4",
    )?
    .execute(params![
        game.rom_path,
        game.folder_id,
        game.file_mtime_ns,
        game_id
    ])?;
    Ok(Some(RelinkedGame {
        game_id: *game_id,
        platform_id: game.platform_id.clone(),
        old_rom_path: old_rom_path.clone(),
        new_rom_path: game.rom_path.clone(),
    }))
}

/// The library may come from another system: both separators count.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Present games without hashes, small files first.
pub fn unhashed_games(conn: &Connection) -> StorageResult<Vec<UnhashedGame>> {
    let mut stmt = conn.prepare_cached(&format!("{SELECT_UNHASHED} ORDER BY file_size, id"))?;
    let rows = stmt.query_map([], unhashed_game_of)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The game `id` if it is one of [`unhashed_games`].
pub fn unhashed_game(conn: &Connection, id: i64) -> StorageResult<Option<UnhashedGame>> {
    let mut stmt = conn.prepare_cached(&format!("{SELECT_UNHASHED} AND id = ?1"))?;
    Ok(stmt.query_row(params![id], unhashed_game_of).optional()?)
}

const SELECT_UNHASHED: &str =
    "SELECT id, platform_id, folder_id, rom_path, file_size, file_mtime_ns FROM games
     WHERE sha1 = '' AND missing = 0 AND folder_id IS NOT NULL";

fn unhashed_game_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<UnhashedGame> {
    Ok(UnhashedGame {
        id: r.get(0)?,
        platform_id: r.get(1)?,
        folder_id: r.get(2)?,
        rom_path: r.get(3)?,
        file_size: r.get(4)?,
        file_mtime_ns: r.get(5)?,
    })
}

/// Stores the hashes of `unhashed` with everything that follows from them (`game`). A missing
/// game with the same sha1 was this file before it was moved or renamed: its play history,
/// favourite, edits and artwork go to `unhashed`, which keeps its id, and it is reported as
/// relinked. `None` when the row has changed or gone since `unhashed` was read.
pub fn complete_unhashed_game(
    conn: &mut Connection,
    unhashed: &UnhashedGame,
    game: &ScannedGame,
    now: i64,
) -> StorageResult<Option<UpsertOutcome>> {
    let tx = conn.transaction()?;
    if unhashed_game(&tx, unhashed.id)?.as_ref() != Some(unhashed) {
        return Ok(None);
    }
    let mut outcome = upsert_scanned_in_transaction(&tx, std::slice::from_ref(game), now)?;
    let moved: Option<(i64, String)> = tx
        .prepare_cached(
            "SELECT id, rom_path FROM games WHERE sha1 = ?1 AND platform_id = ?2 AND missing = 1
             ORDER BY id LIMIT 1",
        )?
        .query_row(params![game.sha1, game.platform_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    // A row with a history of its own stays apart, as when a file changes in place.
    let has_history = tx
        .prepare_cached("SELECT 1 FROM play_sessions WHERE game_id = ?1")?
        .exists(params![unhashed.id])?;
    if let Some((old, old_rom_path)) = moved.filter(|_| !has_history) {
        take_over(&tx, old, unhashed.id)?;
        outcome.relinked.push(RelinkedGame {
            game_id: unhashed.id,
            platform_id: game.platform_id.clone(),
            old_rom_path,
            new_rom_path: game.rom_path.clone(),
        });
    }
    tx.commit()?;
    Ok(Some(outcome))
}

/// Everything the user has with the game `old` becomes `new`'s; `old` goes.
fn take_over(conn: &Connection, old: i64, new: i64) -> StorageResult<()> {
    let ids = params![old, new];
    conn.execute(
        "UPDATE play_sessions SET game_id = ?2 WHERE game_id = ?1",
        ids,
    )?;
    conn.execute(
        "UPDATE games SET favorite = MAX(games.favorite, o.favorite),
             added_at = MIN(games.added_at, o.added_at)
         FROM (SELECT favorite, added_at FROM games WHERE id = ?1) AS o WHERE games.id = ?2",
        ids,
    )?;
    conn.execute(
        "DELETE FROM game_metadata WHERE game_id = ?2 AND user_edited = 0
           AND EXISTS (SELECT 1 FROM game_metadata WHERE game_id = ?1 AND user_edited = 1)",
        ids,
    )?;
    conn.execute(
        "UPDATE OR IGNORE game_metadata SET game_id = ?2 WHERE game_id = ?1 AND user_edited = 1",
        ids,
    )?;
    conn.execute(
        "DELETE FROM artwork WHERE game_id = ?1 AND status != 'cached'",
        params![new],
    )?;
    conn.execute(
        "UPDATE OR IGNORE artwork SET game_id = ?2 WHERE game_id = ?1",
        ids,
    )?;
    conn.execute("DELETE FROM games WHERE id = ?1", params![old])?;
    Ok(())
}
