//! Remove the local desktop OAuth sign-in when turning off sync or choosing a
//! Local folder. Google's project-wide grant stays active on other devices.

use std::path::Path;

/// Deletes stored OAuth credentials. Cloud data and local saves stay.
pub fn forget_oauth_account(data_root: &Path) -> std::io::Result<()> {
    cloud_sync::delete_account_files(data_root)
}

#[cfg(test)]
mod tests {
    use cloud_sync::{
        account_file, refresh_token_file, save_signed_in_account, OAuthProvider, SecretString,
        StoredAccount,
    };

    use super::*;

    #[test]
    fn stored_google_account_is_deleted_locally() {
        let dir = tempfile::tempdir().unwrap();
        let account = StoredAccount {
            provider: OAuthProvider::GoogleDrive,
            account_id: "perm-1".into(),
            account_label: "me@example.com".into(),
            scopes: vec![],
            signed_in_at: 0,
        };
        save_signed_in_account(dir.path(), &account, &SecretString::new("1//r")).unwrap();
        forget_oauth_account(dir.path()).unwrap();
        assert!(!account_file(dir.path()).exists());
        assert!(!refresh_token_file(dir.path()).exists());

        forget_oauth_account(dir.path()).unwrap();
    }
}
