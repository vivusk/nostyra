//! RetroAchievements lives on the emulation thread alongside the loaded core.
use achievements::{
    AchievementClient, AchievementEvent, ClientOp, Credentials, GameSnapshot, HashRequest,
    LazyMemoryRegions, MemoryReader, PendingEntry, PendingJournal, RegionStatus, ReplayOutcome,
    RequestDispatch, RequestObservation, SnapshotAchievement, UreqTransport,
};
use libretro_host::CoreSession;
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
};

pub struct Launch {
    pub app: tauri::AppHandle,
    pub credentials: Credentials,
    pub request: HashRequest,
    pub root: PathBuf,
    pub content_id: String,
    pub original_rom_hash: Option<String>,
}
static PENDING: Mutex<Option<Launch>> = Mutex::new(None);

pub fn prepare(launch: Option<Launch>) {
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = launch;
}
pub fn take() -> Option<Launch> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).take()
}

pub struct Session {
    client: AchievementClient,
    memory: Rc<RefCell<LazyMemoryRegions>>,
    deferred: Option<HashRequest>,
    original_rom_hash: Option<String>,
    retrying_original_rom: bool,
    root: PathBuf,
    content_id: String,
    user: String,
    journal: PendingJournal,
    notices: Vec<String>,
    identity: Option<(tauri::AppHandle, Credentials)>,
    next_replay: std::time::Instant,
    replay_alive: Arc<std::sync::atomic::AtomicBool>,
    // None is in flight; Some(deadline) is a failed download waiting to retry.
    queued_badges: Arc<Mutex<std::collections::HashMap<PathBuf, Option<std::time::Instant>>>>,
}

impl Session {
    pub fn new(launch: Launch, core: &CoreSession) -> Option<Self> {
        let ua = achievements::user_agent(&core.core_info().name, &core.core_info().version);
        let network = Arc::new(UreqTransport::new(&ua));
        let transport = Arc::new(achievements::OfflineCacheTransport::with_codec(
            network,
            &launch.root,
            Arc::new(crate::mobile_ra_credentials::CacheCodec(launch.app.clone())),
        ));
        let identity = (launch.app.clone(), launch.credentials.clone());
        let mut session = Self::with_transport(
            launch.credentials,
            launch.request,
            launch.root,
            launch.content_id,
            transport,
        )?;
        session.original_rom_hash = launch.original_rom_hash;
        session.identity = Some(identity);
        session.queue_replay();
        Some(session)
    }

    fn with_transport(
        credentials: Credentials,
        request: HashRequest,
        root: PathBuf,
        content_id: String,
        transport: Arc<dyn achievements::ServerTransport>,
    ) -> Option<Self> {
        let memory = Rc::new(RefCell::new(LazyMemoryRegions::new(request.console_id)));
        let reader_memory = memory.clone();
        let reader: MemoryReader = Box::new(move |addr, bytes| {
            reader_memory
                .try_borrow()
                .map_or(0, |regions| regions.read(addr, bytes))
        });
        let client = AchievementClient::new(transport, RequestDispatch::Worker, reader).ok()?;
        client.set_hardcore_enabled(false);
        client.begin_login_with_token(&credentials.user, &credentials.token);
        let journal = PendingJournal::new(&root);
        Some(Self {
            client,
            memory,
            deferred: Some(request),
            original_rom_hash: None,
            retrying_original_rom: false,
            root,
            content_id,
            user: credentials.user,
            journal,
            notices: Vec::new(),
            identity: None,
            next_replay: std::time::Instant::now() + std::time::Duration::from_secs(30),
            replay_alive: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            queued_badges: Arc::new(Mutex::new(std::collections::HashMap::new())),
        })
    }

    pub fn frame(&mut self, core: &CoreSession) {
        self.pump();
        // Where the memory is, without waiting for a core that is still at work on it; it is
        // made to finish the bytes that are read.
        let mut memory = self.memory.borrow_mut();
        memory.prepare_with(core.memory_preparer());
        let state = memory.after_real_frame(core.memory_maps(), &|id| core.memory_place(id));
        drop(memory);
        if state == RegionStatus::Ready {
            if let Some(request) = self.deferred.take() {
                self.client.begin_identify_and_load_game(
                    request.console_id,
                    &request.path,
                    request.data,
                );
            }
            self.client.do_frame();
        } else if state == RegionStatus::Unavailable && self.deferred.take().is_some() {
            self.notices
                .push("RetroAchievements memory is unavailable for this game.".into());
        }
        self.pump();
    }

    pub fn idle(&mut self) {
        self.client.idle();
        self.pump();
    }

    pub fn state_loaded(&mut self) {
        self.memory.borrow_mut().reset();
        if self.client.is_game_loaded() {
            self.client.reset();
        }
    }

    pub fn take_notice(&mut self) -> Option<String> {
        if self.notices.is_empty() {
            None
        } else {
            Some(self.notices.remove(0))
        }
    }

    fn pump(&mut self) {
        if std::time::Instant::now() >= self.next_replay {
            self.next_replay = std::time::Instant::now() + std::time::Duration::from_secs(30);
            self.queue_replay();
            if self.client.is_game_loaded() {
                self.snapshot();
            }
        }
        self.client.complete_ready_requests();
        let observations = self.client.drain_request_observations();
        let journal_guard = crate::mobile_ra_replay::lock_journal();
        for observation in observations {
            match observation {
                RequestObservation::Sent(t) => {
                    let existing = self.journal.list().into_iter().any(|(_, e)| {
                        e.user.eq_ignore_ascii_case(&self.user)
                            && e.kind == t.kind
                            && e.id == t.id
                            && e.game_hash == t.game_hash
                    });
                    if !existing {
                        let entry = PendingEntry {
                            kind: t.kind,
                            id: t.id,
                            hardcore: t.hardcore,
                            game_hash: t.game_hash,
                            user: self.user.clone(),
                            at_unix: chrono::Utc::now().timestamp(),
                            score: t.score,
                        };
                        if let Err(error) = self.journal.write(&entry) {
                            tracing::error!(%error, "could not journal achievement");
                        }
                    }
                }
                RequestObservation::Answered(t, outcome) => {
                    if matches!(
                        outcome,
                        ReplayOutcome::Delivered | ReplayOutcome::Dropped(_)
                    ) {
                        for (path, entry) in self.journal.list() {
                            if entry.user.eq_ignore_ascii_case(&self.user)
                                && entry.kind == t.kind
                                && entry.id == t.id
                                && entry.game_hash == t.game_hash
                            {
                                if let Err(error) = self.journal.remove(&path) {
                                    tracing::warn!(%error, "could not remove achievement journal");
                                }
                            }
                        }
                    }
                }
            }
        }
        drop(journal_guard);
        let mut refresh = false;
        for completion in self.client.drain_completions() {
            if completion.is_login_rejected() {
                if let Some((app, credentials)) = &self.identity {
                    crate::commands::achievements_commands::expire_android_if_current(
                        app,
                        credentials,
                    );
                }
                self.notices
                    .push("RetroAchievements login expired. Sign in again in Settings.".into());
                continue;
            }
            match (completion.op, completion.result) {
                (ClientOp::LoadGame, achievements::RC_OK) => {
                    if self.retrying_original_rom {
                        self.notices.push(
                            "RetroAchievements: using the original ROM's achievements (softcore)."
                                .into(),
                        );
                    } else {
                        let summary = self.client.user_game_summary();
                        if summary.num_core_achievements > 0 {
                            self.notices.push(format!(
                                "RetroAchievements active ({} of {} unlocked, softcore)",
                                summary.num_unlocked_achievements, summary.num_core_achievements
                            ));
                        } else {
                            self.notices
                                .push("RetroAchievements active (softcore).".into());
                        }
                    }
                    refresh = true;
                }
                (ClientOp::LoadGame, achievements::RC_NO_GAME_LOADED) => {
                    let current = self.client.game_info();
                    if let Some(original) = self.original_rom_hash.take().filter(|hash| {
                        current
                            .as_ref()
                            .is_none_or(|game| !hash.eq_ignore_ascii_case(&game.hash))
                    }) {
                        self.retrying_original_rom = true;
                        tracing::info!(
                            "patched ROM unknown to RetroAchievements; trying the original ROM"
                        );
                        self.client.begin_load_game(&original);
                    } else {
                        self.notices
                            .push("RetroAchievements does not recognise this ROM.".into());
                    }
                }
                // The login result already explains why the subsequent load cannot proceed.
                (ClientOp::LoadGame, achievements::RC_LOGIN_REQUIRED) => {}
                (ClientOp::LoginWithToken | ClientOp::LoadGame, achievements::RC_NO_RESPONSE) => {
                    self.notices.push("RetroAchievements is unavailable. Play this game online to load its achievements.".into());
                }
                (ClientOp::LoginWithToken | ClientOp::LoadGame, result)
                    if result != achievements::RC_OK =>
                {
                    tracing::warn!(op = ?completion.op, result, "RetroAchievements request failed");
                    self.notices.push(
                        "RetroAchievements could not load achievements for this game.".into(),
                    );
                }
                _ => {}
            }
        }
        for event in self.client.drain_events() {
            if let AchievementEvent::AchievementTriggered(info) = event {
                self.notices
                    .push(format!("Achievement unlocked: {}", info.title));
                refresh = true;
            }
        }
        if refresh {
            self.snapshot();
        }
    }

    fn queue_replay(&self) {
        let Some((app, expected)) = self.identity.clone() else {
            return;
        };
        if self.journal.list().is_empty() {
            return;
        }
        let root = self.root.clone();
        let alive = self.replay_alive.clone();
        self.client.run_transport_job(Box::new(move |_| {
            use std::sync::atomic::Ordering;
            use tauri::Manager;
            let state = app.state::<crate::app_state::AppState>();
            let network =
                UreqTransport::new(&crate::commands::achievements_commands::launcher_user_agent());
            let codec = Arc::new(crate::mobile_ra_credentials::CacheCodec(app.clone()));
            let summary = achievements::replay_pending_unlocks_guarded(
                &PendingJournal::new(&root),
                &network,
                &expected,
                || {
                    let session = crate::app_state::lock(&state.session);
                    if session.is_none() || !alive.load(Ordering::Acquire) {
                        return None;
                    }
                    let credential_guard = crate::mobile_ra_credentials::lock_credentials();
                    if !matches!(crate::mobile_ra_credentials::load(&app),
                        Ok(Some(ref current)) if current == &expected)
                    {
                        return None;
                    }
                    let journal_guard = crate::mobile_ra_replay::lock_journal();
                    Some((session, credential_guard, journal_guard))
                },
                Some(codec),
            );
            if summary.login_required {
                crate::commands::achievements_commands::expire_android_if_current(&app, &expected);
            }
        }));
    }

    fn snapshot(&self) {
        let Some(game) = self.client.game_info() else {
            return;
        };
        let achievements = self
            .client
            .achievement_list(3, 0)
            .iter()
            .flat_map(|bucket| {
                bucket
                    .achievements
                    .iter()
                    .map(SnapshotAchievement::from_info)
            })
            .collect();
        let snapshot = GameSnapshot {
            schema: achievements::SNAPSHOT_SCHEMA,
            ra_game_id: game.id,
            title: game.title,
            icon_badge: game.badge_name,
            hardcore: false,
            achievements,
            updated_at: chrono::Utc::now().timestamp(),
        };
        let mut images = Vec::new();
        if let (Some(path), Some(url)) = (
            achievements::game_icon_path(&self.root, &snapshot.icon_badge),
            achievements::game_icon_url(&snapshot.icon_badge),
        ) {
            images.push((path, url));
        }
        for achievement in &snapshot.achievements {
            for locked in [true, false] {
                if let (Some(path), Some(url)) = (
                    achievements::badge_path(&self.root, &achievement.badge, locked),
                    achievements::badge_url(&achievement.badge, locked),
                ) {
                    images.push((path, url));
                }
            }
        }
        {
            let now = std::time::Instant::now();
            let mut queued = self.queued_badges.lock().unwrap_or_else(|e| e.into_inner());
            images.retain(|(path, _)| {
                if path.exists() {
                    queued.remove(path);
                    return false;
                }
                match queued.get(path) {
                    Some(None) => false,
                    Some(Some(retry_at)) if *retry_at > now => false,
                    _ => {
                        queued.insert(path.clone(), None);
                        true
                    }
                }
            });
        }
        for (path, url) in images {
            let queued = self.queued_badges.clone();
            self.client.run_background_job(Box::new(move |transport| {
                let saved = transport
                    .download(&url, 1024 * 1024)
                    .ok()
                    .is_some_and(|bytes| {
                        path.parent().is_some_and(|parent| {
                            std::fs::create_dir_all(parent).is_ok()
                                && config_layers::write_atomically(&path, &bytes).is_ok()
                        })
                    });
                let mut queued = queued.lock().unwrap_or_else(|e| e.into_inner());
                if saved {
                    queued.remove(&path);
                } else {
                    queued.insert(
                        path,
                        Some(std::time::Instant::now() + std::time::Duration::from_secs(30)),
                    );
                }
            }));
        }
        if let Err(error) =
            achievements::save_game_snapshot(&self.root, &self.content_id, &snapshot)
        {
            tracing::warn!(%error, "could not write achievement snapshot");
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.replay_alive
            .store(false, std::sync::atomic::Ordering::Release);
    }
}

#[cfg(all(debug_assertions, mobile))]
pub(crate) mod fixture_test {
    use super::*;
    use achievements::{FakeTransport, ServerTransport};
    use libretro_host::{NullAudioSink, NullInputSource, NullVideoSink, SessionConfig};
    use std::{path::Path, time::Duration};

    pub(crate) fn run_fixture(
        core_file: &Path,
        rom: &Path,
        fixtures: &Path,
        root: &Path,
        system: &str,
    ) -> Result<(), String> {
        let spec = system_catalog::system(system).ok_or("invalid system")?;
        let request = achievements::hash_request(spec, rom, None).map_err(|e| e.to_string())?;
        let fake = Arc::new(FakeTransport::from_dir(fixtures).map_err(|e| e.to_string())?);
        let journal = PendingJournal::new(root);
        let credentials = Credentials {
            user: "Tester".into(),
            token: "tok123".into(),
        };
        let (expected_game, expected, icon) = match system {
            id if id == system_catalog::NES.id => (9007, 90071, "9007"),
            id if id == system_catalog::SNES.id => (9003, 90031, "9003"),
            id if id == system_catalog::GBA.id => (9005, 90051, "9005"),
            id if id == system_catalog::GENESIS.id => (9001, 90011, "9001"),
            id if id == system_catalog::SMS.id => (9011, 90111, "9011"),
            _ => return Err("unknown system".into()),
        };
        let badge = expected.to_string();
        let icon_url = achievements::game_icon_url(icon).ok_or("invalid icon")?;
        let open_core = || {
            CoreSession::load(SessionConfig {
                core_path: core_file,
                rom_path: rom,
                system_dir: root,
                save_dir: root,
                rom_data: None,
                staging_dir: None,
                core_options: &[],
                hw_render: None,
                keep_library_loaded: false,
                stage_content: false,
                rumble: false,
            })
            .map_err(|e| e.to_string())
        };
        let start = |user: Credentials, request: HashRequest| {
            let transport: Arc<dyn ServerTransport> =
                Arc::new(achievements::OfflineCacheTransport::new(fake.clone(), root));
            Session::with_transport(user, request, root.to_path_buf(), "test".into(), transport)
                .ok_or_else(|| "cannot start achievement client".to_owned())
        };
        std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
        // Login and game-set answers work, award is sent while offline.
        fake.respond("awardachievement", -2, "offline");
        let mut first_request = request.clone();
        let original_hash = if system == system_catalog::SNES.id {
            let hash = achievements::content_hash(request.console_id, rom, None)
                .ok_or("original ROM hash missing")?;
            let mut patched = std::fs::read(rom).map_err(|e| e.to_string())?;
            *patched.last_mut().ok_or("empty test ROM")? ^= 1;
            first_request.data = Some(patched);
            fake.answer_set_only_for(&hash);
            Some(hash)
        } else {
            None
        };
        {
            let mut core = open_core()?;
            let expect_fallback = original_hash.is_some();
            let mut session = start(credentials.clone(), first_request)?;
            session.original_rom_hash = original_hash;
            let mut video = NullVideoSink::default();
            let mut audio = NullAudioSink::default();
            let mut input = NullInputSource;
            let mut notices = 0;
            let mut fallback_notice = false;
            for _ in 0..3000 {
                core.run_frame(&mut video, &mut audio, &mut input)
                    .map_err(|e| e.to_string())?;
                session.frame(&core);
                while let Some(notice) = session.take_notice() {
                    if notice.starts_with("Achievement unlocked:") {
                        notices += 1;
                    }
                    fallback_notice |= notice.contains("using the original ROM");
                }
                if journal.list().iter().any(|(_, entry)| entry.id == expected) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            if notices != 1 {
                return Err(format!("expected one unlock popup, got {notices}"));
            }
            let set_requests = fake
                .kinds()
                .iter()
                .filter(|kind| *kind == "achievementsets")
                .count();
            if fallback_notice != expect_fallback
                || set_requests != 1 + usize::from(expect_fallback)
            {
                return Err("unexpected original ROM fallback".into());
            }
            let snapshot = achievements::load_game_snapshot(root, "test")
                .map_err(|e| e.to_string())?
                .ok_or("snapshot missing")?;
            // Initial media requests fail; make the server available in the same
            // session, expire the backoff and run the normal periodic pump.
            for _ in 0..200 {
                let settled = session
                    .queued_badges
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .values()
                    .all(Option::is_some);
                if fake.downloads_requested().len() >= 3 && settled {
                    break;
                }
                session.idle();
                std::thread::sleep(Duration::from_millis(5));
            }
            if fake.downloads_requested().len() < 3 {
                return Err("initial media downloads did not run".into());
            }
            for locked in [true, false] {
                let url = achievements::badge_url(&badge, locked).ok_or("invalid badge")?;
                fake.serve_download(&url, b"fixture-badge".to_vec());
            }
            fake.serve_download(&icon_url, b"fixture-icon".to_vec());
            {
                let mut queued = session
                    .queued_badges
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                for retry_at in queued.values_mut() {
                    if retry_at.is_some() {
                        *retry_at = Some(std::time::Instant::now());
                    }
                }
            }
            session.next_replay = std::time::Instant::now();
            session.idle();
            for _ in 0..200 {
                if achievements::badge_path(root, &badge, false).is_some_and(|p| p.exists())
                    && achievements::badge_path(root, &badge, true).is_some_and(|p| p.exists())
                    && achievements::game_icon_path(root, icon).is_some_and(|p| p.exists())
                {
                    break;
                }
                session.idle();
                std::thread::sleep(Duration::from_millis(5));
            }
            for path in [
                achievements::badge_path(root, &badge, false),
                achievements::badge_path(root, &badge, true),
                achievements::game_icon_path(root, icon),
            ] {
                if !path.is_some_and(|p| p.is_file()) {
                    return Err("badge or icon was not cached".into());
                }
            }
            if snapshot.ra_game_id != expected_game {
                return Err(format!(
                    "wrong game ID {}, expected {}",
                    snapshot.ra_game_id, expected_game
                ));
            }
            if !snapshot
                .achievements
                .iter()
                .any(|entry| entry.id == expected && entry.unlocked)
            {
                return Err("expected unlocked achievement in snapshot".into());
            }
        }
        if journal
            .list()
            .iter()
            .filter(|(_, entry)| entry.id == expected)
            .count()
            != 1
        {
            return Err("offline unlock was not journaled exactly once".into());
        }
        // Restart the launcher offline and retry without starting another game.
        let background_transport = achievements::OfflineCacheTransport::new(fake.clone(), root);
        let offline_summary =
            crate::mobile_ra_replay::replay_for(root, &credentials, &background_transport);
        if offline_summary.delivered != 0 || journal.list().len() != 1 {
            return Err("offline startup lost pending unlock".into());
        }
        // Wrong account must leave the original user's pending unlock untouched.
        let before = fake
            .kinds()
            .iter()
            .filter(|kind| *kind == "awardachievement")
            .count();
        let other = Credentials {
            user: "Other".into(),
            token: "other".into(),
        };
        crate::mobile_ra_replay::replay_for(root, &other, &background_transport);
        let after = fake
            .kinds()
            .iter()
            .filter(|kind| *kind == "awardachievement")
            .count();
        if before != after || journal.list().len() != 1 {
            return Err("other account replayed an unlock".into());
        }
        // Restart offline: cached set and login must load and pending unlock must not pop again.
        for kind in ["login2", "achievementsets", "startsession"] {
            fake.respond(kind, -2, "offline");
        }
        {
            let mut core = open_core()?;
            let mut session = start(credentials.clone(), request)?;
            let mut video = NullVideoSink::default();
            let mut audio = NullAudioSink::default();
            let mut input = NullInputSource;
            for _ in 0..500 {
                core.run_frame(&mut video, &mut audio, &mut input)
                    .map_err(|e| e.to_string())?;
                session.frame(&core);
                while let Some(notice) = session.take_notice() {
                    if notice.starts_with("Achievement unlocked:") {
                        return Err("offline restart repeated popup".into());
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            if !session.client.is_game_loaded() {
                return Err("offline cached set did not load".into());
            }
        }
        fake.respond("awardachievement", 200, r#"{"Success":true,"Score":15,"SoftcoreScore":8,"AchievementID":0,"AchievementsRemaining":1}"#);
        let resumed_transport = achievements::OfflineCacheTransport::new(fake.clone(), root);
        let summary = crate::mobile_ra_replay::replay_for(root, &credentials, &resumed_transport);
        if summary.delivered != 1 || !journal.list().is_empty() {
            return Err(format!("pending unlock did not replay: {summary:?}"));
        }
        let delivered = fake
            .kinds()
            .iter()
            .filter(|kind| *kind == "awardachievement")
            .count();
        crate::mobile_ra_replay::replay_for(root, &credentials, &resumed_transport);
        if fake
            .kinds()
            .iter()
            .filter(|kind| *kind == "awardachievement")
            .count()
            != delivered
        {
            return Err("unlock replayed more than once".into());
        }
        Ok(())
    }
}

#[cfg(all(debug_assertions, target_os = "android"))]
#[allow(unsafe_code)] // JNI export is used only by instrumentation tests.
mod android_fixture_test {
    use jni::{
        objects::{JClass, JString},
        JNIEnv,
    };
    use std::path::Path;

    #[no_mangle]
    pub extern "system" fn Java_com_nostyra_launcher_AchievementTestDriver_run(
        mut env: JNIEnv,
        _: JClass,
        core: JString,
        rom: JString,
        fixtures: JString,
        root: JString,
        system: JString,
    ) -> jni::sys::jstring {
        let result = (|| {
            let mut arg = |value: JString| {
                env.get_string(&value)
                    .map(|s| String::from(s))
                    .map_err(|e| e.to_string())
            };
            let core = arg(core)?;
            let rom = arg(rom)?;
            let fixtures = arg(fixtures)?;
            let root = arg(root)?;
            let system = arg(system)?;
            super::fixture_test::run_fixture(
                Path::new(&core),
                Path::new(&rom),
                Path::new(&fixtures),
                Path::new(&root),
                &system,
            )
        })();
        let message = match result {
            Ok(()) => "ok".to_owned(),
            Err(error) => error,
        };
        env.new_string(message)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    }
}
