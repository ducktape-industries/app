//! Where a network's keys live on this device: the directory of `remotes/` under the
//! ducktape home that `noded_client::keyring` bound to its chain; and the password-locked
//! key file from before keys moved into the OS.

use std::path::PathBuf;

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
) -> Result<commonware_cryptography::ed25519::PrivateKey, Phrase> {
    let key = keystore::userkey::open_user_key_at(&session_key_path(keyring)?, password)
        .map_err(super::user_error)?;
    if let Err(error) = super::device_key::save(keyring, &key) {
        tracing::info!(target: "ducktape::keys", error = %error.of(Tongue::English), "password-locked key not moved into the OS");
    }
    Ok(key)
}
