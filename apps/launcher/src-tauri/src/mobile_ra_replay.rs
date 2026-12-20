//! Retry offline RetroAchievements awards without starting another game.
use achievements::{Credentials, PendingJournal};
#[cfg(any(test, all(target_os = "android", debug_assertions)))]
use achievements::{ReplaySummary, ServerTransport};
#[cfg(any(test, all(target_os = "android", debug_assertions)))]
use std::path::Path;
#[cfg(mobile)]
use std::sync::{Mutex, MutexGuard};

// Android session observations and replay commits both touch the same journal.
// Network calls never hold this lock.
#[cfg(mobile)]
static JOURNAL_LOCK: Mutex<()> = Mutex::new(());
#[cfg(mobile)]
pub fn lock_journal() -> MutexGuard<'static, ()> {
    JOURNAL_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

/// Token as well as user must match before clearing an expired session.
pub fn same_login(current: Option<&Credentials>, expected: &Credentials) -> bool {
    current == Some(expected)
}

#[cfg(any(test, all(target_os = "android", debug_assertions)))]
pub fn replay_for(
    account_root: &Path,
    credentials: &Credentials,
    transport: &dyn ServerTransport,
) -> ReplaySummary {
    achievements::replay_pending_unlocks(&PendingJournal::new(account_root), transport, credentials)
}

#[cfg(mobile)]
pub fn start(app: &tauri::AppHandle) {
    if std::env::var("NOSTYRA_OFFLINE").is_ok_and(|value| value == "1") {
        return;
    }
    let app = app.clone();
    if let Err(error) = std::thread::Builder::new()
        .name("android-ra-replay".into())
        .spawn(move || loop {
            replay_current(&app);
            std::thread::sleep(std::time::Duration::from_secs(30));
        })
    {
        tracing::warn!(%error, "cannot start achievement replay");
    }
}

#[cfg(mobile)]
fn replay_current(app: &tauri::AppHandle) {
    use std::sync::Arc;
    use tauri::Manager;

    let state = app.state::<crate::app_state::AppState>();
    // Snapshot credentials under the lock, then let Play and logout proceed while
    // the network request runs. A fresh guard validates both again before writes.
    let credentials = {
        let guard = crate::mobile_ra_credentials::lock_credentials();
        let result = crate::mobile_ra_credentials::load(app);
        drop(guard);
        let Ok(Some(credentials)) = result else {
            return;
        };
        credentials
    };
    let root =
        crate::mobile_ra_credentials::account_root(&state.paths.data_root, &credentials.user);
    let network = achievements::UreqTransport::new(
        &crate::commands::achievements_commands::launcher_user_agent(),
    );
    let codec = Arc::new(crate::mobile_ra_credentials::CacheCodec(app.clone()));
    let summary = achievements::replay_pending_unlocks_guarded(
        &PendingJournal::new(&root),
        &network,
        &credentials,
        || {
            let session = crate::app_state::lock(&state.session);
            if session.is_some() {
                return None;
            }
            let credentials_guard = crate::mobile_ra_credentials::lock_credentials();
            if !matches!(crate::mobile_ra_credentials::load(app),
                Ok(Some(ref current)) if current == &credentials)
            {
                return None;
            }
            let journal_guard = lock_journal();
            Some((session, credentials_guard, journal_guard))
        },
        Some(codec),
    );
    if summary.login_required {
        crate::commands::achievements_commands::expire_android_if_current(app, &credentials);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use achievements::{FakeTransport, PendingEntry, PendingKind};

    #[test]
    fn expiry_does_not_clear_changed_user_or_rotated_token() {
        let old = Credentials {
            user: "Tester".into(),
            token: "old".into(),
        };
        let newer = Credentials {
            user: "Tester".into(),
            token: "new".into(),
        };
        let other = Credentials {
            user: "Other".into(),
            token: "old".into(),
        };
        assert!(same_login(Some(&old), &old));
        assert!(!same_login(Some(&newer), &old));
        assert!(!same_login(Some(&other), &old));
        assert!(!same_login(None, &old));
    }

    #[test]
    fn retry_after_restart_replays_only_the_active_account() {
        let dir = tempfile::tempdir().unwrap();
        let journal = PendingJournal::new(dir.path());
        let entry = PendingEntry {
            kind: PendingKind::Unlock,
            id: 9,
            hardcore: false,
            game_hash: "abc".into(),
            user: "Tester".into(),
            at_unix: 1,
            score: None,
        };
        journal.write(&entry).unwrap();
        let credentials = Credentials {
            user: "Tester".into(),
            token: "tok123".into(),
        };
        let fake = FakeTransport::new();
        fake.respond("awardachievement", -2, "offline");
        assert_eq!(replay_for(dir.path(), &credentials, &fake).delivered, 0);
        assert_eq!(journal.list().len(), 1);
        let other = Credentials {
            user: "Other".into(),
            token: "other".into(),
        };
        assert_eq!(replay_for(dir.path(), &other, &fake).delivered, 0);
        assert_eq!(journal.list().len(), 1);
        fake.respond("awardachievement", 200,
            r#"{"Success":true,"Score":15,"SoftcoreScore":8,"AchievementID":0,"AchievementsRemaining":1}"#);
        // A new replay call models a fresh app process reading its journal from disk.
        assert_eq!(replay_for(dir.path(), &credentials, &fake).delivered, 1);
        assert!(journal.list().is_empty());
        assert_eq!(replay_for(dir.path(), &credentials, &fake).delivered, 0);
    }
}
