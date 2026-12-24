//! Where a network's keys live on this device: the directory of `remotes/` under the
//! ducktape home that `noded_client::keyring` bound to its chain; and the password-locked
//! key file from before keys moved into the OS.

use std::path::{Path, PathBuf};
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
    keystore::wallet::active_user_key(&keystore_root(keyring)?).map_err(|error| {
        tracing::info!(target: "ducktape::keys", %error, "no password-locked key named");
        phrase(
            "This device's key needs attention: try again, or read without a key.",
            "이 기기의 키를 확인해야 합니다. 다시 시도하거나 키 없이 읽으세요.",
        )
    })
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

/// A file that reads as a locked key and does not open was given another password.
fn opened(path: &Path, password: &str) -> Result<(keystore::Kind, keystore::kind::Seed), Phrase> {
    keystore::userkey::read_user_key_file(path).map_err(|error| {
        phrase(
            format!("This device's key could not be read: {error}"),
            format!("이 기기의 키를 읽지 못했습니다: {error}"),
        )
    })?;
    keystore::userkey::user_key_seed_at(path, password).map_err(|error| {
        tracing::info!(target: "ducktape::keys", %error, "the password-locked key did not open");
        phrase("Wrong password.", "암호가 틀렸습니다.")
    })
}

pub(crate) fn open_password_locked(
    keyring: &str,
    password: &str,
) -> Result<Arc<dyn noded_client::Signer>, Phrase> {
    let (kind, seed) = opened(&session_key_path(keyring)?, password)?;
    let key = kind.signer(&seed);
    if let Err(error) = super::device_key::save(keyring, kind, seed) {
        tracing::info!(target: "ducktape::keys", error = %error.of(Tongue::English), "password-locked key not moved into the OS");
    }
    Ok(Arc::new(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locked_key_says_wrong_password_and_a_broken_file_that_it_does_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let (locked, broken) = (dir.path().join("locked"), dir.path().join("broken"));
        let line =
            keystore::userkey::seal_user_key(keystore::Kind::Ed25519, &[7; 32], "correct horse")
                .unwrap();
        keystore::userkey::write_user_key_new(&locked, &line).unwrap();
        keystore::userkey::write_user_key_new(&broken, &line[..line.len() / 2]).unwrap();
        assert!(opened(&locked, "correct horse").is_ok());
        let said = |path: &Path| {
            let refused = opened(path, "battery staple").err().unwrap();
            refused.of(Tongue::Korean).to_string()
        };
        assert_eq!(said(&locked), "암호가 틀렸습니다.");
        assert!(
            said(&broken).contains("읽지 못했습니다"),
            "{}",
            said(&broken)
        );
    }
}
