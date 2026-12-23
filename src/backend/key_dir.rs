//! Where a network's keys live on this device: the directory of `remotes/` under the
//! ducktape home that `noded_client::keyring` bound to its chain; and the password-locked
//! key file from before keys moved into the OS.

use std::path::PathBuf;
use std::sync::Arc;

use ducktape_host::locale::{Phrase, Tongue, phrase};

pub(crate) fn keystore_root(keyring: &str) -> Result<PathBuf, Phrase> {
    let named = !keyring.is_empty() && !keyring.contains(['/', '\\']) && keyring != "..";
    if !named {
        return Err(phrase(
            "the node named no network",
            "노드가 네트워크 이름을 알려 주지 않았습니다.",
        ));
    }
    Ok(ducktape_host::contract::os().dirs().remotes.join(keyring))
}

fn session_key_path(keyring: &str) -> Result<PathBuf, Phrase> {
    keystore::wallet::active_user_key(&keystore_root(keyring)?).map_err(super::user_error)
}

pub(crate) fn key_exists(keyring: &str) -> bool {
    let Ok(path) = session_key_path(keyring) else {
        return false;
    };
    !matches!(
        keystore::userkey::key_file_state(&path),
        keystore::userkey::KeyFileState::Absent
    )
}

pub(crate) fn open_password_locked(
    keyring: &str,
    password: &str,
) -> Result<Arc<dyn noded_client::Signer>, Phrase> {
    let path = session_key_path(keyring)?;
    let (kind, seed) =
        keystore::userkey::user_key_seed_at(&path, password).map_err(super::user_error)?;
    let key = kind.signer(&seed);
    if let Err(error) = super::device_key::save(keyring, kind, seed) {
        tracing::info!(target: "ducktape::keys", error = %error.of(Tongue::English), "password-locked key not moved into the OS");
    }
    Ok(Arc::new(key))
}
