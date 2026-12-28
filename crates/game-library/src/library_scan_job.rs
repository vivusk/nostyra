//! Scans every library folder in two passes: A = walk + mark vanished files missing
//! (all folders, see `library_scan_discovery`), B = per folder skip unchanged → list large
//! games by what their header says, without hashes (`content_hashing` reads those after the
//! scan) → hash the others (parallel) → DAT match → batched upsert (moved/renamed files
//! relink by sha1). Holds the database lock only per batch so the UI can list games while
//! a scan runs.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use rayon::prelude::*;
use storage_db::{
    list_unhashed_games, upsert_scanned_batch, Connection, FileFingerprint, LibraryFolder,
    ScannedGame, UpsertOutcome,
};
use system_catalog::ALL_SYSTEMS;

use crate::dat_pending_resolution::resolve_dat_pending;
use crate::dat_rematch::rematch_unidentified;
use crate::folder_scanner::DiscoveredFile;
use crate::library_error::LibraryError;
use crate::library_scan_discovery::{discover_folder, FolderDiscovery};
use crate::library_scan_options::ScanOptions;
pub use crate::library_scan_summary::{ScanProgress, ScanSummary};
use crate::scan_counter::ScanCounter;
use crate::scanned_game_builder::{build_scanned_game, build_unhashed_game};
use crate::system_catalogs::SystemCatalogs;

/// Files per database transaction.
const BATCH_SIZE: usize = 50;
/// Bytes hashed per database transaction: about two seconds from a slow drive, so that games
/// show up all the time.
const BATCH_BYTES: u64 = 64 * 1024 * 1024;
/// Hashing is I/O bound; more threads just thrash the disk.
const MAX_HASH_THREADS: usize = 4;

/// Scans `folders` for games of every registry system and writes the results
/// (metadata of matched games included). `now` (unix seconds) stamps new games.
/// Only a worker-pool failure aborts; folder problems go to `folder_errors`.
pub fn scan_library(
    db: &Mutex<Connection>,
    folders: &[LibraryFolder],
    catalogs: &SystemCatalogs,
    now: i64,
    progress: &(dyn Fn(&ScanProgress) + Sync),
    cancel: &AtomicBool,
) -> Result<ScanSummary, LibraryError> {
    scan_library_with_options(
        db,
        folders,
        catalogs,
        now,
        progress,
        cancel,
        ScanOptions::default(),
    )
}

/// [`scan_library`] with opt-in single-ROM archive discovery.
#[allow(clippy::too_many_arguments)]
pub fn scan_library_with_options(
    db: &Mutex<Connection>,
    folders: &[LibraryFolder],
    catalogs: &SystemCatalogs,
    now: i64,
    progress: &(dyn Fn(&ScanProgress) + Sync),
    cancel: &AtomicBool,
    options: ScanOptions,
) -> Result<ScanSummary, LibraryError> {
    let mut summary = ScanSummary::default();
    let mut discoveries = Vec::with_capacity(folders.len());
    for folder in folders {
        if cancel.load(Ordering::Relaxed) {
            // Pass A partial: only `missing` flags were written; the next scan heals.
            summary.cancelled = true;
            return Ok(summary);
        }
        progress(&ScanProgress {
            folder_path: folder.path.clone(),
            ..ScanProgress::default()
        });
        match discover_folder(db, folder, &ALL_SYSTEMS, options) {
            Ok(found) => discoveries.push(found),
            Err(err) => summary
                .folder_errors
                .push((folder.path.clone(), err.to_string())),
        }
    }

    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_HASH_THREADS));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .map_err(|err| LibraryError::ThreadPool(err.to_string()))?;
    for found in discoveries {
        let path = found.folder.path.clone();
        // Accumulates in place, so work committed before a storage error is kept.
        if let Err(err) = scan_discovered_folder(
            db,
            found,
            catalogs,
            now,
            progress,
            cancel,
            &pool,
            options,
            &mut summary,
        ) {
            summary.folder_errors.push((path, err.to_string()));
        }
        if summary.cancelled {
            break;
        }
    }
    Ok(summary)
}

/// Pass B for one folder, adding its results to `summary` as they happen.
#[allow(clippy::too_many_arguments)]
fn scan_discovered_folder(
    db: &Mutex<Connection>,
    found: FolderDiscovery,
    catalogs: &SystemCatalogs,
    now: i64,
    progress: &(dyn Fn(&ScanProgress) + Sync),
    cancel: &AtomicBool,
    pool: &rayon::ThreadPool,
    options: ScanOptions,
    summary: &mut ScanSummary,
) -> Result<(), LibraryError> {
    let FolderDiscovery {
        folder,
        mut discovered,
        known,
        missing,
    } = found;
    resolve_dat_pending(&mut discovered, catalogs);
    summary.missing += missing;
    summary.skipped += discovered.skipped;
    summary.failures.extend(discovered.failures);
    summary.notes.extend(discovered.notes);
    let (unchanged, to_hash): (Vec<&DiscoveredFile>, Vec<&DiscoveredFile>) = discovered
        .files
        .iter()
        .partition(|file| known.get(&file.path) == Some(&fingerprint(file)));
    summary.unchanged += unchanged.len();
    summary.rematched += rematch_unidentified(db, folder.id, &unchanged, catalogs, now)?;
    let counter = ScanCounter::new(
        progress,
        &folder.path,
        discovered.files.len(),
        unchanged.len(),
    );

    // Large games first: a few small reads each, so all of them are listed at once.
    let mut to_hash_now = Vec::with_capacity(to_hash.len());
    for batch in to_hash.chunks(BATCH_SIZE) {
        if cancel.load(Ordering::Relaxed) {
            summary.cancelled = true;
            return Ok(());
        }
        let quick: Vec<_> = pool.install(|| {
            let above = options.hash_later_above;
            let list = |file: &&DiscoveredFile| {
                build_unhashed_game(file, folder.id, catalogs.get(file.system.id), above)
            };
            batch.par_iter().map(list).collect()
        });
        let mut games = Vec::new();
        for (file, result) in batch.iter().zip(quick) {
            match result {
                Ok(Some(game)) => games.push(game),
                Ok(None) => {
                    to_hash_now.push(*file);
                    continue;
                }
                Err(failure) => summary.failures.push(failure),
            }
            counter.add(file);
        }
        if !games.is_empty() {
            let outcome = list_unhashed_games(&mut lock(db), &games, now)?;
            summarise(summary, &games, outcome);
        }
    }

    for batch in batches(&to_hash_now) {
        if cancel.load(Ordering::Relaxed) {
            summary.cancelled = true;
            break;
        }
        let results: Vec<_> = pool.install(|| {
            let hash = |file: &&DiscoveredFile| {
                let game = build_scanned_game(file, folder.id, catalogs.get(file.system.id));
                counter.add(file);
                game
            };
            batch.par_iter().map(hash).collect()
        });
        let mut games = Vec::with_capacity(results.len());
        for result in results {
            match result {
                Ok(game) => games.push(game),
                Err(failure) => summary.failures.push(failure),
            }
        }
        let outcome = upsert_scanned_batch(&mut lock(db), &games, now)?;
        summarise(summary, &games, outcome);
    }
    counter.finish();
    Ok(())
}

/// Splits `files` where [`BATCH_SIZE`] or [`BATCH_BYTES`] is reached.
fn batches<'a>(files: &'a [&'a DiscoveredFile]) -> impl Iterator<Item = &'a [&'a DiscoveredFile]> {
    let mut rest = files;
    std::iter::from_fn(move || {
        let mut bytes = 0u64;
        let full = rest.iter().position(|file| {
            bytes = bytes.saturating_add(file.size);
            bytes >= BATCH_BYTES
        });
        let (batch, after) =
            rest.split_at(full.map_or(rest.len(), |last| last + 1).min(BATCH_SIZE));
        rest = after;
        (!batch.is_empty()).then_some(batch)
    })
}

fn summarise(summary: &mut ScanSummary, games: &[ScannedGame], outcome: UpsertOutcome) {
    let matched = games.iter().filter(|game| game.dat_name.is_some()).count();
    summary.matched += matched;
    summary.unmatched += games.len() - matched;
    summary.added += outcome.inserted;
    summary.updated += outcome.updated;
    summary.relinked += outcome.relinked.len();
    summary.relinked_games.extend(outcome.relinked);
}

fn fingerprint(file: &DiscoveredFile) -> FileFingerprint {
    FileFingerprint {
        size: i64::try_from(file.size).unwrap_or(i64::MAX),
        mtime_ns: file.mtime_ns,
    }
}

/// A panic while holding the lock cannot leave SQLite half-written (transactions roll
/// back), so a poisoned mutex is safe to keep using.
pub(crate) fn lock(db: &Mutex<Connection>) -> MutexGuard<'_, Connection> {
    db.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
