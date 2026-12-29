//! Storage-independent document provider seam for the mobile library scanner.
use crate::mobile_staged_game::{
    accepts_extension, holds_only_discs, is_disc_only, is_sheet, GameFiles, StagedGame,
};
use game_library::{ScanFailure, ScanSummary, SystemCatalogs};
use std::{
    collections::HashSet,
    fs::File,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};
use storage_db::{Connection, LibraryFolder};

#[derive(Clone, Debug, serde::Deserialize)]
pub struct Document {
    pub uri: String,
    pub name: String,
    pub size: Option<u64>,
    pub parent: Option<String>,
}

pub trait DocumentProvider {
    fn list(&self, tree: &str) -> Result<Vec<Document>, String>;
    fn stage(&self, uri: &str, limit: u64) -> Result<PathBuf, String>;
    /// [`GameFiles::open`]
    #[cfg_attr(not(unix), allow(dead_code))]
    fn open(&self, _uri: &str) -> Option<(File, PathBuf)> {
        None
    }
}

/// The files of one game while it is identified.
struct ScanFiles<'a, P>(&'a P, &'a AtomicBool);

impl<P: DocumentProvider> GameFiles for ScanFiles<'_, P> {
    fn copy(&self, uri: &str, limit: u64) -> Result<PathBuf, String> {
        if self.1.load(Ordering::Relaxed) {
            return Err("Scan cancelled.".into());
        }
        self.0.stage(uri, limit)
    }

    fn open(&self, uri: &str) -> Option<(File, PathBuf)> {
        self.0.open(uri)
    }
}

/// Complete discovery for all readable trees before relinking any files.
pub fn scan<P: DocumentProvider>(
    provider: &P,
    db: &Mutex<Connection>,
    folders: &[LibraryFolder],
    catalogs: &SystemCatalogs,
    cancel: &AtomicBool,
    now: i64,
) -> Result<ScanSummary, String> {
    let mut outcome = ScanSummary::default();
    let mut listings = Vec::new();
    for folder in folders {
        if cancel.load(Ordering::Relaxed) {
            return Ok(outcome);
        }
        match provider.list(&folder.path) {
            Ok(mut files) => {
                files.retain(|doc| !game_library::is_mac_sidecar(&doc.name));
                listings.push((folder, files));
            }
            Err(error) => outcome.folder_errors.push((folder.path.clone(), error)),
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(outcome);
    }
    let mut games = Vec::new();
    let mut hidden_tracks = HashSet::new();
    for (folder, files) in &listings {
        let mut ordered: Vec<_> = files.iter().collect();
        ordered.sort_by_key(|doc| !extension(doc).is_some_and(is_sheet));
        for doc in ordered {
            if cancel.load(Ordering::Relaxed) {
                return Ok(outcome);
            }
            let Some(ext) = extension(doc) else {
                continue;
            };
            if hidden_tracks.contains(&doc.uri) {
                continue;
            }
            if !crate::mobile_platform_catalog::MOBILE_SYSTEMS
                .iter()
                .any(|system| {
                    accepts_extension(system, ext)
                        && doc.size.is_none_or(|size| system.accepts_size(size))
                })
            {
                outcome.skipped += 1;
                continue;
            }
            let siblings = if is_sheet(ext) {
                files
                    .iter()
                    .filter(|entry| entry.parent == doc.parent)
                    .map(|entry| (entry.name.as_str(), entry))
                    .collect()
            } else {
                Default::default()
            };
            // Everything that identifies a disc is ours, whatever core will play it.
            // So large a file is a disc, too, whatever else has its extension.
            let is_large = doc.size.is_some_and(|size| holds_only_discs(ext, size));
            let in_place = is_disc_only(ext) || is_large;
            let game_files = ScanFiles(provider, cancel);
            let staged = match StagedGame::new(&doc.uri, ext, in_place, &siblings, &game_files) {
                Ok(staged) => staged,
                Err(error) => {
                    outcome.failures.push(ScanFailure {
                        path: doc.name.clone().into(),
                        reason: error,
                    });
                    continue;
                }
            };
            match identify(&staged.rom, doc, ext, folder.id, catalogs) {
                Ok(Some(game)) => {
                    hidden_tracks.extend(staged.members.iter().cloned());
                    games.push(game);
                }
                Ok(None) => outcome.skipped += 1,
                Err(error) => outcome.failures.push(ScanFailure {
                    path: doc.name.clone().into(),
                    reason: error,
                }),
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
                .filter(|path| !present.contains(path.as_str()) || hidden_tracks.contains(*path))
                .cloned(),
        );
    }
    let result = storage_db::apply_scan_results(&mut db, &missing, &games, now)
        .map_err(|e| e.to_string())?;
    outcome.added = result.inserted;
    outcome.updated = result.updated;
    outcome.missing = missing.len();
    outcome.relinked = result.relinked.len();
    outcome.relinked_games = result.relinked;
    Ok(outcome)
}

fn extension(doc: &Document) -> Option<&str> {
    Path::new(&doc.name).extension()?.to_str()
}

fn identify(
    path: &Path,
    doc: &Document,
    ext: &str,
    folder_id: i64,
    catalogs: &SystemCatalogs,
) -> Result<Option<storage_db::ScannedGame>, String> {
    let size = content_file_source::len(path).map_err(|e| e.to_string())?;
    let systems = crate::mobile_platform_catalog::MOBILE_SYSTEMS;
    let system =
        match system_catalog::classify_among(systems, ext, size, path, &disc_image::DiscImageProbe)
        {
            Ok(system) => system,
            Err(_) => {
                let candidates = system_catalog::dat_identified_candidates(systems, ext, size);
                if candidates.is_empty() {
                    return Ok(None);
                }
                let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
                let Some(system) =
                    game_library::dat_identified_system(&bytes, &candidates, |spec| {
                        Some(&catalogs.get(spec.id).dat)
                    })
                else {
                    return Ok(None);
                };
                system
            }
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
    // The path is ours, so what the title has from it is not the user's name for the game. That is
    // also so for a game that the DAT knows by its serial alone.
    let folder = path.parent().and_then(Path::file_name);
    let from_path = [path.file_stem(), folder]
        .into_iter()
        .flatten()
        .filter_map(|name| name.to_str())
        .any(|name| game.title == name || game.title == game_library::display_title(name));
    // A PSP eboot names itself: its file is always `EBOOT.PBP`.
    let names_itself =
        system.id == system_catalog::PSP.id && ext.eq_ignore_ascii_case("pbp") && !from_path;
    if from_path || (game.dat_name.is_none() && !names_itself) {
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
        /// Files can be opened in place, and have to be if only discs have their extension.
        #[cfg_attr(not(unix), allow(dead_code))] // set by the unix tests
        opens: bool,
    }
    impl DocumentProvider for FakeProvider {
        fn list(&self, tree: &str) -> Result<Vec<Document>, String> {
            self.folders
                .get(tree)
                .cloned()
                .unwrap_or_else(|| Err("permission lost".into()))
        }
        fn stage(&self, uri: &str, _limit: u64) -> Result<PathBuf, String> {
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
        fn open(&self, uri: &str) -> Option<(File, PathBuf)> {
            let bytes = self.files.get(uri)?.as_ref().ok()?;
            let mut file = tempfile::tempfile().ok()?;
            file.write_all(bytes).ok()?;
            let link = tempfile::NamedTempFile::new().ok()?.path().to_owned();
            self.opens.then_some((file, link))
        }
    }
    fn document(uri: &str, name: &str) -> Document {
        Document {
            uri: uri.into(),
            name: name.into(),
            size: None,
            parent: None,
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
    ) -> ScanSummary {
        scan(provider, db, folders, catalogs, &AtomicBool::new(false), 0).unwrap()
    }
    #[test]
    fn scans_added_cartridges_without_staging_disc_sized_bin_files() {
        let (db, folders, catalogs) = setup();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test-assets/roms");
        let mut provider = FakeProvider::default();
        let systems = [
            ("gb", system_catalog::GB),
            ("gbc", system_catalog::GBC),
            ("gen", system_catalog::GENESIS),
            ("sms", system_catalog::SMS),
            ("gg", system_catalog::GG),
            ("sg", system_catalog::SG1000),
            ("a26", system_catalog::ATARI2600),
            ("a78", system_catalog::ATARI7800),
            ("lnx", system_catalog::LYNX),
        ];
        let mut documents = vec![Document {
            size: Some(system_catalog::PS2.max_bytes + 1),
            ..document("disc", "track.bin")
        }];
        for (ext, _) in &systems {
            let filename = format!("nostyra-test.{ext}");
            provider.files.insert(
                (*ext).into(),
                Ok(std::fs::read(root.join(&filename)).unwrap()),
            );
            documents.push(document(ext, &filename));
        }
        provider.folders.insert("content://a".into(), Ok(documents));
        provider.folders.insert("content://b".into(), Ok(vec![]));
        let summary = run(&provider, &db, &folders, &catalogs);
        assert!(summary.folder_errors.is_empty() && summary.failures.is_empty());
        let found = games(&db);
        assert_eq!(found.len(), systems.len());
        for (ext, system) in systems {
            assert!(found
                .iter()
                .any(|game| game.rom_path == ext && game.platform_id == system.id));
        }
    }
    #[test]
    fn scans_a_playstation_cue_and_hides_its_bin_track() {
        let (db, folders, catalogs) = setup();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test-assets/roms");
        let mut provider = FakeProvider::default();
        let cue = document("cue", "nostyra-test-psx.cue");
        let bin = document("bin", "nostyra-test-psx.bin");
        for entry in [&cue, &bin] {
            provider.files.insert(
                entry.uri.clone(),
                Ok(std::fs::read(root.join(&entry.name)).unwrap()),
            );
        }
        let cue_text = std::fs::read_to_string(root.join(&cue.name))
            .unwrap()
            .to_ascii_lowercase()
            .replace("file ", "file\t")
            .replace("track ", "track\t");
        provider
            .files
            .insert(cue.uri.clone(), Ok(cue_text.into_bytes()));
        provider
            .folders
            .insert("content://a".into(), Ok(vec![bin, cue]));
        // What macOS leaves on an SD card; it is not even opened.
        let sidecar = document("sidecar", "._nostyra-test-psx.cue");
        provider
            .folders
            .insert("content://b".into(), Ok(vec![sidecar]));
        let summary = run(&provider, &db, &folders, &catalogs);
        assert!(summary.folder_errors.is_empty() && summary.failures.is_empty());
        let found = games(&db);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].rom_path, "cue");
        assert_eq!(found[0].platform_id, system_catalog::PSX.id);
        assert_eq!(
            found[0].sha1,
            game_library::game_content_sha1(
                &root.join("nostyra-test-psx.cue"),
                &system_catalog::PSX,
            )
            .unwrap()
        );
    }
    #[cfg(unix)]
    #[test]
    fn scans_a_dreamcast_gdi_in_place_and_hides_its_tracks() {
        const NAMES: [&str; 4] = [
            "nostyra-test-dc (Track 1).bin",
            "nostyra-test-dc (Track 2).raw",
            "nostyra-test-dc (Track 3).bin",
            "nostyra-test-dc.gdi",
        ];
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test-assets/roms");
        for opens in [true, false] {
            let (db, folders, catalogs) = setup();
            let mut provider = FakeProvider {
                opens,
                ..Default::default()
            };
            for name in NAMES {
                let bytes = std::fs::read(root.join(name)).unwrap();
                provider.files.insert(name.into(), Ok(bytes));
            }
            let documents = NAMES.map(|name| document(name, name)).to_vec();
            provider.folders.insert("content://a".into(), Ok(documents));
            provider.folders.insert("content://b".into(), Ok(vec![]));
            let summary = run(&provider, &db, &folders, &catalogs);
            assert!(summary.folder_errors.is_empty() && summary.failures.is_empty());
            let found = games(&db);
            assert_eq!(found.len(), 1, "{found:?}");
            assert_eq!(found[0].rom_path, NAMES[3]);
            assert_eq!(found[0].platform_id, system_catalog::DREAMCAST.id);
            let system = &system_catalog::DREAMCAST;
            let desktop = game_library::game_content_sha1(&root.join(NAMES[3]), system);
            assert_eq!(found[0].sha1, desktop.unwrap());
            // The sheet alone is copied.
            let copies = provider.staged_paths.lock().unwrap().len();
            assert_eq!(copies, if opens { 1 } else { 4 });
        }
    }
    #[cfg(unix)]
    #[test]
    fn scans_psp_discs_and_eboots_in_place() {
        const NAMES: [(&str, &str); 3] = [
            ("nostyra-test-psp.iso", "nostyra-test-psp"),
            ("nostyra-test-psp.cso", "nostyra-test-psp"),
            ("nostyra-test-psp/EBOOT.PBP", "Nostyra Test PSP"),
        ];
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test-assets/roms");
        for opens in [true, false] {
            let (db, folders, catalogs) = setup();
            let mut provider = FakeProvider {
                opens,
                ..Default::default()
            };
            let mut documents = Vec::new();
            for (path, _) in NAMES {
                let bytes = std::fs::read(root.join(path)).unwrap();
                provider.files.insert(path.into(), Ok(bytes));
                documents.push(document(path, path.rsplit('/').next().unwrap()));
            }
            // The title of this one is gone.
            let mut nameless = std::fs::read(root.join(NAMES[2].0)).unwrap();
            let title = b"Nostyra Test PSP";
            let mut places = nameless.windows(title.len());
            let at = places.position(|bytes| bytes == title).unwrap();
            nameless[at..at + title.len()].fill(0);
            provider.files.insert("nameless".into(), Ok(nameless));
            documents.push(document("nameless", "Game.PBP"));
            provider.folders.insert("content://a".into(), Ok(documents));
            provider.folders.insert("content://b".into(), Ok(vec![]));
            let summary = run(&provider, &db, &folders, &catalogs);
            assert!(summary.folder_errors.is_empty() && summary.failures.is_empty());
            let found = games(&db);
            assert_eq!(found.len(), 4, "{found:?}");
            let game = |path: &str| found.iter().find(|game| game.rom_path == path).unwrap();
            for (path, title) in NAMES {
                let game = game(path);
                let system = &system_catalog::PSP;
                let desktop = game_library::game_content_sha1(&root.join(path), system);
                assert_eq!(game.sha1, desktop.unwrap(), "{path}");
                assert_eq!(game.platform_id, system.id);
                assert_eq!(game.title, title, "{path}");
                assert_eq!(game.serial.as_deref(), Some("NSTY-00001"));
            }
            assert_eq!(game("nameless").title, "Game");
            let copies = provider.staged_paths.lock().unwrap().len();
            assert_eq!(copies, if opens { 0 } else { 4 });
        }
    }
    #[cfg(unix)]
    #[test]
    fn a_game_known_by_its_serial_keeps_the_name_of_its_file() {
        let database = tempfile::tempdir().unwrap();
        let dat = r#"clrmamepro (
	name "Sony - PlayStation Portable"
)

game (
	name "Another Name (USA)"
	region "USA"
	serial "NSTY-00001"
	rom ( name "Another Name (USA).iso" size 1 crc 00000001 sha1 0000000000000000000000000000000000000001 serial "NSTY-00001" )
)
"#;
        std::fs::write(database.path().join("Sony - PlayStation Portable.dat"), dat).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test-assets/roms");
        for opens in [true, false] {
            let (db, folders, _) = setup();
            let catalogs = SystemCatalogs::new(Some(database.path().into()));
            let mut provider = FakeProvider {
                opens,
                ..Default::default()
            };
            let bytes = std::fs::read(root.join("nostyra-test-psp.iso")).unwrap();
            provider.files.insert("disc".into(), Ok(bytes));
            let documents = vec![document("disc", "My Game (Europe).iso")];
            provider.folders.insert("content://a".into(), Ok(documents));
            provider.folders.insert("content://b".into(), Ok(vec![]));
            run(&provider, &db, &folders, &catalogs);
            let game = games(&db).remove(0);
            assert_eq!(game.dat_name.as_deref(), Some("Another Name (USA)"));
            assert_eq!(game.title, "My Game");
        }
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
        crate::mobile_account_saves::begin_switch(root.path(), "a", "b").unwrap();
        crate::mobile_account_saves::stage_library(root.path(), "a", &db.lock().unwrap()).unwrap();
        crate::mobile_account_saves::mark_prepared(root.path()).unwrap();
        crate::mobile_account_saves::recover_switch(root.path(), "b").unwrap();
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
        assert!(crate::mobile_account_saves::restore(root.path(), "a", &readded_unit).unwrap());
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
        assert_eq!(result.added, 2);
        assert_eq!(result.failures.len(), 1);
        assert_eq!(result.failures[0].path, Path::new("bad.gba"));
        assert!(result.folder_errors.is_empty());
        assert_eq!(games(&db).len(), 2);
        p.folders
            .insert("content://b".into(), Err("incomplete listing".into()));
        let retry = run(&p, &db, &folders, &catalogs);
        assert_eq!(retry.folder_errors.len(), 1);
        assert_eq!(retry.failures.len(), 1);
        assert_eq!(retry.missing, 0);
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
            let moved = run(&p, &db, &folders, &catalogs);
            assert_eq!((moved.relinked, moved.added), (1, 0));
            assert_eq!(moved.relinked_games[0].game_id, original.id);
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
