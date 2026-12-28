//! The hashes of games that a scan listed without them (`storage_db::unhashed_games`). They
//! are read in the background, one game at a time while nothing else needs the drive; a game
//! that is wanted now (Play, a setting or a save of its own) goes first.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::thread::sleep;
use std::time::{Duration, Instant};

use game_library::{read_game_hashes, HashesRead};
use storage_db::{RelinkedGame, UnhashedGame};
use tauri::{AppHandle, Manager};

use crate::app_events::{
    emit, GameReadProgressPayload, SessionPayload, GAME_IDENTIFIED, GAME_READ_ENDED,
    GAME_READ_PROGRESS,
};
use crate::app_state::{lock, unix_now, AppState};
use crate::command_error::{CommandError, CommandResult};
use crate::relinked_game_files::migrate_relinked_game_files;

const PROGRESS_EVERY: Duration = Duration::from_millis(100);
const LOOK_AGAIN: Duration = Duration::from_millis(50);

#[derive(Default)]
pub struct ContentHashing {
    /// Held while a game is read: two at once would only slow each other down.
    turn: Mutex<()>,
    /// Games somebody waits for, each with "no longer".
    waited: Mutex<Vec<(i64, Arc<AtomicBool>)>>,
    background: Mutex<Background>,
    /// Tells the UI; `None` in tests.
    app: Option<AppHandle>,
}

#[derive(Default)]
struct Background {
    running: bool,
    /// Asked to start while running: look at every game once more.
    again: bool,
}

/// Registered in `waited` as long as it lives.
struct Waiting<'a> {
    hashing: &'a ContentHashing,
    game_id: i64,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        lock(&self.hashing.waited).retain(|(_, flag)| !Arc::ptr_eq(flag, &self.cancelled));
        let game_id = self.game_id;
        if let (Some(app), (false, _)) = (&self.hashing.app, self.hashing.wanted(game_id)) {
            emit(app, GAME_READ_ENDED, SessionPayload { game_id });
        }
    }
}

impl ContentHashing {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app: Some(app),
            ..Self::default()
        }
    }

    fn wait_for(&self, game_id: i64) -> Waiting<'_> {
        let cancelled = Arc::<AtomicBool>::default();
        lock(&self.waited).push((game_id, cancelled.clone()));
        Waiting {
            hashing: self,
            game_id,
            cancelled,
        }
    }

    /// Whoever waits for `game_id` gives up.
    pub fn cancel(&self, game_id: i64) {
        for (id, cancelled) in lock(&self.waited).iter() {
            if *id == game_id {
                cancelled.store(true, Ordering::Relaxed);
            }
        }
    }

    /// (`game_id` is waited for, another game is).
    fn wanted(&self, game_id: i64) -> (bool, bool) {
        let waited = lock(&self.waited);
        let this = waited.iter().filter(|(id, _)| *id == game_id).count();
        (this > 0, waited.len() > this)
    }
}

/// Makes sure that `game_id` has its hashes, and with them its save folder and config file:
/// reads the game now if a scan left that for later. `Ok(false)`: cancelled. Callers hold no
/// lock and run off the main thread. An unknown or missing game is left to the caller.
pub fn ensure_identified(state: &AppState, game_id: i64) -> CommandResult<bool> {
    let hashing = &state.hashing;
    let unhashed = || storage_db::unhashed_game(&state.db(), game_id);
    // Phones hash every game as they add it.
    if cfg!(mobile) || unhashed()?.is_none() {
        return Ok(true);
    }
    let waiting = hashing.wait_for(game_id);
    let cancelled = || waiting.cancelled.load(Ordering::Relaxed);
    loop {
        if cancelled() {
            return Ok(false);
        }
        let _turn = match hashing.turn.try_lock() {
            Ok(turn) => turn,
            Err(TryLockError::Poisoned(turn)) => turn.into_inner(),
            Err(TryLockError::WouldBlock) => {
                sleep(LOOK_AGAIN);
                continue;
            }
        };
        let Some(game) = unhashed()? else {
            return Ok(true);
        };
        match read_and_store(state, &game, &|| !cancelled())? {
            HashesRead::Stored(_) => return Ok(true),
            HashesRead::Stopped | HashesRead::Outdated => {}
            HashesRead::Failed(failure) => {
                return Err(CommandError::new(
                    "storage",
                    format!("Cannot read the game file: {}", failure.reason),
                ))
            }
        }
    }
}

/// Reads the games that still wait, on a thread of its own. Called when the app starts and
/// after each scan; a file that cannot be read is tried again by the next call.
pub fn start(app: &AppHandle) {
    if cfg!(mobile) {
        return;
    }
    let state = app.state::<AppState>();
    {
        let mut background = lock(&state.hashing.background);
        background.again = true;
        if background.running {
            return;
        }
        background.running = true;
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        loop {
            {
                let mut background = lock(&state.hashing.background);
                if !std::mem::take(&mut background.again) {
                    background.running = false;
                    return;
                }
            }
            match read_waiting_games(&state) {
                Ok(0) => {}
                Ok(read) => {
                    tracing::info!(read, "games read in the background");
                    // Some are known only now.
                    crate::commands::artwork_auto_fetch_hook::maybe_start_artwork_fetch(
                        &app, &state, false,
                    );
                }
                Err(err) => tracing::warn!(err = %err.message, "games not read"),
            }
        }
    });
}

fn read_waiting_games(state: &AppState) -> CommandResult<usize> {
    // Kept from one game to the next.
    let _catalogs = state.catalogs.open();
    let mut read = 0;
    let mut failed = Vec::new();
    loop {
        let waiting = storage_db::unhashed_games(&state.db())?;
        let Some(game) = waiting.into_iter().find(|game| !failed.contains(&game.id)) else {
            return Ok(read);
        };
        if !may_read(state, game.id) {
            sleep(Duration::from_millis(500));
            continue;
        }
        let _turn = lock(&state.hashing.turn);
        // Read meanwhile for somebody who waited, or gone.
        if storage_db::unhashed_game(&state.db(), game.id)?.as_ref() != Some(&game) {
            continue;
        }
        match read_and_store(state, &game, &|| may_read(state, game.id))? {
            HashesRead::Stored(_) => read += 1,
            HashesRead::Stopped | HashesRead::Outdated => {}
            HashesRead::Failed(failure) => {
                tracing::info!(path = %failure.path.display(), reason = %failure.reason, "game not read");
                failed.push(game.id);
            }
        }
    }
}

/// The drive is free for the background: no game runs or starts, no scan, and nobody waits
/// for another game than `game_id`.
fn may_read(state: &AppState, game_id: i64) -> bool {
    let idle = match state.session.try_lock() {
        Ok(session) => session.is_none(),
        Err(TryLockError::Poisoned(session)) => session.into_inner().is_none(),
        Err(TryLockError::WouldBlock) => false,
    };
    idle && lock(&state.scan_cancel).is_none() && !state.hashing.wanted(game_id).1
}

fn read_and_store(
    state: &AppState,
    game: &UnhashedGame,
    goes_on: &dyn Fn() -> bool,
) -> CommandResult<HashesRead> {
    let hashing = &state.hashing;
    let reported = std::cell::Cell::new(None::<Instant>);
    let progress = |done: u64, total: u64| {
        let due = reported
            .get()
            .is_none_or(|at| at.elapsed() >= PROGRESS_EVERY);
        if due && hashing.wanted(game.id).0 {
            reported.set(Some(Instant::now()));
            if let Some(app) = &hashing.app {
                let game_id = game.id;
                let payload = GameReadProgressPayload {
                    game_id,
                    done,
                    total,
                };
                emit(app, GAME_READ_PROGRESS, payload);
            }
        }
        goes_on()
    };
    let read = read_game_hashes(
        &state.db,
        &state.catalogs.open(),
        game,
        unix_now(),
        &progress,
    )?;
    if let HashesRead::Stored(outcome) = &read {
        move_files(state, &outcome.relinked);
        if let Some(app) = &hashing.app {
            emit(app, GAME_IDENTIFIED, SessionPayload { game_id: game.id });
        }
    }
    Ok(read)
}

/// The save folder and game config of a renamed game follow it to its new name.
pub fn move_files(state: &AppState, relinked: &[RelinkedGame]) {
    if relinked.is_empty() {
        return;
    }
    // Session lock held for the whole move: Play cannot start a game mid-move.
    let session = lock(&state.session);
    migrate_relinked_game_files(
        &state.paths.data_root,
        &state.db(),
        relinked,
        session.as_ref().map(|s| s.game_id),
    );
}

#[cfg(test)]
#[path = "content_hashing_tests.rs"]
mod tests;
