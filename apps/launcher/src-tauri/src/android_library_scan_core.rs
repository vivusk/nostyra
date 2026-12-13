//! Storage-independent document provider seam for the Android library scanner.
use game_library::SystemCatalogs;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};
use storage_db::{Connection, LibraryFolder, RelinkedGame};

#[derive(Clone, Debug, serde::Deserialize)]
pub struct Document {
    pub uri: String,
    pub name: String,
}

pub trait DocumentProvider {
    fn list(&self, tree: &str) -> Result<Vec<Document>, String>;
    fn stage(&self, uri: &str) -> Result<PathBuf, String>;
}

#[derive(Default)]
pub struct Outcome {
    pub errors: Vec<String>,
    pub relinked: Vec<RelinkedGame>,
}

/// Complete discovery for all readable trees before relinking any files.
pub fn scan<P: DocumentProvider>(
    provider: &P,
    db: &Mutex<Connection>,
    folders: &[LibraryFolder],
    catalogs: &SystemCatalogs,
    cancel: &AtomicBool,
    now: i64,
) -> Result<Outcome, String> {
    let mut outcome = Outcome::default();
    let mut listings = Vec::new();
    for folder in folders {
        if cancel.load(Ordering::Relaxed) {
            return Ok(outcome);
        }
        match provider.list(&folder.path) {
            Ok(files) => listings.push((folder, files)),
            Err(error) => outcome.errors.push(format!("{}: {error}", folder.path)),
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(outcome);
    }
    let mut games = Vec::new();
    for (folder, files) in &listings {
        for doc in files {
            if cancel.load(Ordering::Relaxed) {
                return Ok(outcome);
            }
            let path = match provider.stage(&doc.uri) {
                Ok(path) => path,
                Err(error) => {
                    outcome.errors.push(format!("{}: {error}", doc.name));
                    continue;
                }
            };
            let game = identify(&path, doc, folder.id, catalogs);
            let _ = std::fs::remove_file(&path);
            match game {
                Ok(Some(game)) => games.push(game),
                Ok(None) => (),
                Err(error) => outcome.errors.push(format!("{}: {error}", doc.name)),
            }
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(outcome);
    }
    let mut db = db.lock().unwrap_or_else(|error| error.into_inner());
    let mut missing = Vec::new();
    for (folder, files) in &listings {
        let present: HashSet<_> = files.iter().map(|doc| doc.uri.as_str()).collect();
        let known = storage_db::file_fingerprints(&db, folder.id).map_err(|e| e.to_string())?;
        missing.extend(
            known
                .keys()
                .filter(|path| !present.contains(path.as_str()))
                .cloned(),
        );
    }
    let result = storage_db::apply_scan_results(&mut db, &missing, &games, now)
        .map_err(|e| e.to_string())?;
    outcome.relinked.extend(result.relinked);
    Ok(outcome)
}

fn identify(
    path: &Path,
    doc: &Document,
    folder_id: i64,
    catalogs: &SystemCatalogs,
) -> Result<Option<storage_db::ScannedGame>, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    let Some(ext) = Path::new(&doc.name)
        .extension()
        .and_then(|ext| ext.to_str())
    else {
        return Ok(None);
    };
    let systems = [
        &system_catalog::NES,
        &system_catalog::SNES,
        &system_catalog::GBA,
    ];
    let Ok(system) =
        system_catalog::classify_among(&systems, ext, size, path, &disc_image::DiscImageProbe)
    else {
        return Ok(None);
    };
    let file = game_library::DiscoveredFile {
        path: path.to_string_lossy().into_owned(),
        size,
        mtime_ns: 0,
        system,
    };
    let mut game = game_library::build_scanned_game(&file, folder_id, catalogs.get(system.id))
        .map_err(|e| e.reason)?;
    game.rom_path = doc.uri.clone();
    if game.dat_name.is_none() {
        let stem = Path::new(&doc.name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&doc.name);
        game.title = game_library::display_title(stem);
    }
    Ok(Some(game))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::HashMap, io::Write};

    #[derive(Default)]
    struct FakeProvider {
        folders: HashMap<String, Result<Vec<Document>, String>>,
        files: HashMap<String, Result<Vec<u8>, String>>,
        cancel_after_stage: Option<std::sync::Arc<AtomicBool>>,
        staged_paths: Mutex<Vec<PathBuf>>,
    }
    impl DocumentProvider for FakeProvider {
        fn list(&self, tree: &str) -> Result<Vec<Document>, String> {
            self.folders
                .get(tree)
                .cloned()
                .unwrap_or_else(|| Err("permission lost".into()))
        }
        fn stage(&self, uri: &str) -> Result<PathBuf, String> {
            let bytes = self
                .files
                .get(uri)
                .cloned()
                .unwrap_or_else(|| Err("read failed".into()))?;
            let mut file = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
            file.write_all(&bytes).map_err(|e| e.to_string())?;
            let (_, path) = file.keep().map_err(|e| e.to_string())?;
            self.staged_paths.lock().unwrap().push(path.clone());
            if let Some(flag) = &self.cancel_after_stage {
                flag.store(true, Ordering::Relaxed);
            }
            Ok(path)
        }
    }
    fn document(uri: &str, name: &str) -> Document {
        Document {
            uri: uri.into(),
            name: name.into(),
        }
    }
    fn nes() -> Vec<u8> {
        let mut data = vec![0; 8192];
        data[..4].copy_from_slice(b"NES\x1a");
        data
    }
    fn setup() -> (Mutex<Connection>, Vec<LibraryFolder>, SystemCatalogs) {
        let db = storage_db::open_in_memory_database().unwrap();
        let a = storage_db::add_library_folder(&db, "content://a", 0).unwrap();
        let b = storage_db::add_library_folder(&db, "content://b", 0).unwrap();
        (Mutex::new(db), vec![a, b], SystemCatalogs::new(None))
    }
    fn games(db: &Mutex<Connection>) -> Vec<storage_db::Game> {
        storage_db::list_games(&db.lock().unwrap(), &Default::default()).unwrap()
    }
    fn run(
        provider: &FakeProvider,
        db: &Mutex<Connection>,
        folders: &[LibraryFolder],
        catalogs: &SystemCatalogs,
    ) -> Outcome {
        scan(provider, db, folders, catalogs, &AtomicBool::new(false), 0).unwrap()
    }
    #[test]
    fn detached_game_save_survives_account_switch_and_readd() {
        let (db, folders, catalogs) = setup();
        let mut provider = FakeProvider::default();
        provider
            .folders
            .insert("content://a".into(), Ok(vec![document("old", "game.nes")]));
        provider.files.insert("old".into(), Ok(nes()));
        run(&provider, &db, &folders, &catalogs);
        let game = games(&db).remove(0);
        let root = tempfile::tempdir().unwrap();
        let target = crate::commands::game_data_target::GameDataTarget::from_game(&game);
        let unit = crate::cloud_unit_guard::game_sync_units(root.path(), &target)
            .unwrap()
            .remove(0);
        std::fs::create_dir_all(unit.local_dir()).unwrap();
        std::fs::write(unit.local_dir().join("save.srm"), b"pending-a").unwrap();
        storage_db::remove_library_folder(&mut db.lock().unwrap(), folders[0].id).unwrap();
        assert!(games(&db).is_empty());
        crate::android_account_saves::begin_switch(root.path(), "a", "b").unwrap();
        crate::android_account_saves::stage_library(root.path(), "a", &db.lock().unwrap()).unwrap();
        crate::android_account_saves::mark_prepared(root.path()).unwrap();
        crate::android_account_saves::recover_switch(root.path(), "b").unwrap();
        std::fs::write(unit.local_dir().join("save.srm"), b"progress-b").unwrap();
        let readded =
            storage_db::add_library_folder(&db.lock().unwrap(), "content://a", 1).unwrap();
        run(&provider, &db, &[readded], &catalogs);
        let readded_game = games(&db).remove(0);
        let readded_target =
            crate::commands::game_data_target::GameDataTarget::from_game(&readded_game);
        let readded_unit = crate::cloud_unit_guard::game_sync_units(root.path(), &readded_target)
            .unwrap()
            .remove(0);
        assert_eq!(readded_unit.key(), unit.key());
        assert!(crate::android_account_saves::restore(root.path(), "a", &readded_unit).unwrap());
        assert_eq!(
            std::fs::read(readded_unit.local_dir().join("save.srm")).unwrap(),
            b"pending-a"
        );
    }
    #[test]
    fn failed_file_and_folder_do_not_block_other_files_or_delete_rows() {
        let (db, folders, catalogs) = setup();
        let mut p = FakeProvider::default();
        p.folders.insert(
            "content://a".into(),
            Ok(vec![
                document("good", "good.nes"),
                document("bad", "bad.gba"),
            ]),
        );
        p.folders.insert(
            "content://b".into(),
            Ok(vec![document("other", "other.nes")]),
        );
        p.files.insert("good".into(), Ok(nes()));
        p.files.insert("other".into(), Ok(nes()));
        p.files
            .insert("bad".into(), Err("too large or unreadable".into()));
        let result = run(&p, &db, &folders, &catalogs);
        assert_eq!(result.errors.len(), 1);
        assert_eq!(games(&db).len(), 2);
        p.folders
            .insert("content://b".into(), Err("incomplete listing".into()));
        run(&p, &db, &folders, &catalogs);
        assert_eq!(games(&db).len(), 2);
    }
    #[test]
    fn moving_between_folders_preserves_favorite_in_both_orders() {
        for reverse in [false, true] {
            let (db, mut folders, catalogs) = setup();
            if reverse {
                folders.reverse();
            }
            let mut p = FakeProvider::default();
            p.folders
                .insert("content://a".into(), Ok(vec![document("old", "game.nes")]));
            p.folders.insert("content://b".into(), Ok(vec![]));
            p.files.insert("old".into(), Ok(nes()));
            p.files.insert("new".into(), Ok(nes()));
            run(&p, &db, &folders, &catalogs);
            let original = games(&db).remove(0);
            storage_db::set_favorite(&db.lock().unwrap(), original.id, true).unwrap();
            p.folders.insert("content://a".into(), Ok(vec![]));
            p.folders
                .insert("content://b".into(), Ok(vec![document("new", "game.nes")]));
            run(&p, &db, &folders, &catalogs);
            let updated = games(&db);
            assert_eq!(updated.len(), 1);
            assert_eq!(updated[0].id, original.id);
            assert!(updated[0].favorite);
            assert_eq!(
                updated[0].sha1,
                game_library::hash_rom_bytes(&nes(), &system_catalog::NES).sha1
            );
        }
    }
    #[test]
    fn snes_copier_header_does_not_change_identity() {
        let (db, folders, catalogs) = setup();
        let mut provider = FakeProvider::default();
        let raw = vec![42; 32768];
        let mut headered = vec![0; 512];
        headered.extend_from_slice(&raw);
        provider.folders.insert(
            "content://a".into(),
            Ok(vec![
                document("sfc", "game.sfc"),
                document("smc", "game.smc"),
            ]),
        );
        provider.folders.insert("content://b".into(), Ok(vec![]));
        provider.files.insert("sfc".into(), Ok(raw));
        provider.files.insert("smc".into(), Ok(headered));
        run(&provider, &db, &folders, &catalogs);
        let found = games(&db);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].sha1, found[1].sha1);
    }
    #[test]
    fn mid_scan_cancel_cleans_staging_and_keeps_existing_rows() {
        let (db, folders, catalogs) = setup();
        let mut provider = FakeProvider::default();
        provider
            .folders
            .insert("content://a".into(), Ok(vec![document("old", "old.nes")]));
        provider.folders.insert("content://b".into(), Ok(vec![]));
        provider.files.insert("old".into(), Ok(nes()));
        scan(
            &provider,
            &db,
            &folders,
            &catalogs,
            &AtomicBool::new(false),
            0,
        )
        .unwrap();
        let original = games(&db).remove(0);
        provider
            .folders
            .insert("content://a".into(), Ok(vec![document("new", "new.nes")]));
        provider.files.insert("new".into(), Ok(nes()));
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        provider.cancel_after_stage = Some(cancel.clone());
        scan(&provider, &db, &folders, &catalogs, &cancel, 0).unwrap();
        let after = games(&db);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].id, original.id);
        assert_eq!(after[0].rom_path, "old");
        assert!(provider
            .staged_paths
            .lock()
            .unwrap()
            .iter()
            .all(|path| !path.exists()));
    }

    #[test]
    fn duplicate_locator_is_single_row_but_duplicate_names_are_distinct() {
        let (db, folders, catalogs) = setup();
        let mut provider = FakeProvider::default();
        provider.folders.insert(
            "content://a".into(),
            Ok(vec![
                document("one", "same.nes"),
                document("one", "same.nes"),
                document("two", "same.nes"),
            ]),
        );
        provider.folders.insert("content://b".into(), Ok(vec![]));
        provider.files.insert("one".into(), Ok(nes()));
        let mut other = nes();
        other[20] = 1;
        provider.files.insert("two".into(), Ok(other));
        scan(
            &provider,
            &db,
            &folders,
            &catalogs,
            &AtomicBool::new(false),
            0,
        )
        .unwrap();
        let found = games(&db);
        assert_eq!(found.len(), 2);
        assert_ne!(found[0].rom_path, found[1].rom_path);
    }

    #[test]
    fn cancellation_preserves_rows() {
        let (db, folders, catalogs) = setup();
        let mut p = FakeProvider::default();
        p.folders
            .insert("content://a".into(), Ok(vec![document("old", "game.nes")]));
        p.folders.insert("content://b".into(), Ok(vec![]));
        p.files.insert("old".into(), Ok(nes()));
        run(&p, &db, &folders, &catalogs);
        p.folders.insert("content://a".into(), Ok(vec![]));
        scan(&p, &db, &folders, &catalogs, &AtomicBool::new(true), 0).unwrap();
        assert_eq!(games(&db).len(), 1);
    }
}
