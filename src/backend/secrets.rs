//! A view's secrets on the desktop (`contract::Secrets`): one item each in the OS key store
//! beside this device's key, or, with `DUCKTAPE_DEVICE_KEY_STORE=file`, one file each that
//! only this user can read.

use std::path::{Path, PathBuf};

use ducktape_host::contract::{KeyRefusal, Secrets};
use ducktape_host::locale::phrase;

pub(crate) struct DesktopSecrets;

impl Secrets for DesktopSecrets {
    fn get(&self, name: &str) -> rt::Fut<'static, Result<Option<Vec<u8>>, KeyRefusal>> {
        let name = name.to_owned();
        on_key_store(move || kept(&name))
    }

    fn set(&self, name: &str, value: Option<Vec<u8>>) -> rt::Fut<'static, Result<(), KeyRefusal>> {
        let name = name.to_owned();
        on_key_store(move || keep(&name, value.as_deref()))
    }
}

fn on_key_store<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, KeyRefusal> + Send + 'static,
) -> rt::Fut<'static, Result<T, KeyRefusal>> {
    let worked = rt::task::blocking(work);
    Box::pin(async move {
        worked.await.unwrap_or_else(|_| {
            Err(KeyRefusal::Broken(phrase(
                "The key store's work did not finish.",
                "키 저장소가 작업을 마치지 못했습니다.",
            )))
        })
    })
}

fn kept(name: &str) -> Result<Option<Vec<u8>>, KeyRefusal> {
    if super::device_key::file_only() {
        return read(&folder()?, name);
    }
    match entry(name)?.get_secret() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(refused(error)),
    }
}

fn keep(name: &str, value: Option<&[u8]>) -> Result<(), KeyRefusal> {
    if super::device_key::file_only() {
        return write(&folder()?, name, value);
    }
    let entry = entry(name)?;
    let done = match value {
        Some(value) => entry.set_secret(value),
        None => match entry.delete_credential() {
            Err(keyring::Error::NoEntry) => Ok(()),
            removed => removed,
        },
    };
    done.map_err(refused)
}

fn entry(name: &str) -> Result<keyring::Entry, KeyRefusal> {
    let home = ducktape_home::root()
        .map_err(super::no_home)
        .map_err(KeyRefusal::NoStore)?;
    let account = format!("{}:{name}", home.display());
    keystore::device::entry(super::device_key::SERVICE, &account).map_err(refused)
}

fn refused(error: keyring::Error) -> KeyRefusal {
    refused_on(error, cfg!(target_os = "linux"))
}

fn refused_on(error: keyring::Error, secret_service: bool) -> KeyRefusal {
    keystore::device::reset_failed_store(&error);
    let no_store = secret_service && matches!(error, keyring::Error::PlatformFailure(_));
    match no_store {
        true => KeyRefusal::NoStore(super::device_key::refused(error)),
        false => KeyRefusal::Denied(phrase(
            format!("This computer's key store refused: {error}"),
            format!("이 컴퓨터의 키 저장소가 거절했습니다: {error}"),
        )),
    }
}

fn folder() -> Result<PathBuf, KeyRefusal> {
    ducktape_home::root()
        .map(|home| ducktape_home::secrets(&home))
        .map_err(super::no_home)
        .map_err(KeyRefusal::NoStore)
}

fn file(folder: &Path, name: &str) -> PathBuf {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(name.as_bytes());
    folder.join(
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
    )
}

fn read(folder: &Path, name: &str) -> Result<Option<Vec<u8>>, KeyRefusal> {
    match std::fs::read(file(folder, name)) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(KeyRefusal::Denied(phrase(
            format!("This secret could not be read: {error}"),
            format!("이 비밀값을 읽지 못했습니다: {error}"),
        ))),
    }
}

fn write(folder: &Path, name: &str, value: Option<&[u8]>) -> Result<(), KeyRefusal> {
    let path = file(folder, name);
    let done = match value {
        Some(value) => crate::os::private_dir(folder)
            .and_then(|()| noded_client::fs::atomic_write(&path, value, true)),
        None => match std::fs::remove_file(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        },
    };
    done.map_err(|error| {
        KeyRefusal::Denied(phrase(
            format!("This secret could not be kept: {error}"),
            format!("이 비밀값을 보관하지 못했습니다: {error}"),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_host::locale::Tongue;

    mod failed_store;

    #[test]
    fn only_a_secret_service_that_is_not_there_reads_as_no_key_store() {
        let failed = || keyring::Error::PlatformFailure("no answer".into());
        let locked = || keyring::Error::NoStorageAccess("locked".into());
        assert!(matches!(refused_on(failed(), true), KeyRefusal::NoStore(_)));
        assert!(matches!(refused_on(failed(), false), KeyRefusal::Denied(_)));
        assert!(matches!(refused_on(locked(), true), KeyRefusal::Denied(_)));
        assert!(matches!(refused_on(locked(), false), KeyRefusal::Denied(_)));
        let cancelled = refused_on(
            keyring::Error::PlatformFailure("User canceled the operation.".into()),
            false,
        );
        assert!(
            cancelled
                .sentence()
                .of(Tongue::Korean)
                .contains("User canceled the operation."),
            "{cancelled:?}"
        );
    }

    #[test]
    fn a_file_secret_is_kept_read_and_removed_where_only_this_user_reads_it() {
        let folder =
            std::env::temp_dir().join(format!("ducktape-secrets-{}", rand::random::<u64>()));
        let name = "view-secret:dev_2301:aa01:telegram:dc_2f2";
        let other = "view-secret:dev_2301:bb02:telegram:dc_2f2";
        assert_eq!(read(&folder, name), Ok(None));
        write(&folder, name, Some(b"auth key")).unwrap();
        assert_eq!(read(&folder, name), Ok(Some(b"auth key".to_vec())));
        assert_eq!(read(&folder, other), Ok(None));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&folder), 0o700);
            assert_eq!(mode(&file(&folder, name)) & 0o077, 0);
        }
        write(&folder, name, None).unwrap();
        write(&folder, name, None).unwrap();
        assert_eq!(read(&folder, name), Ok(None));
        let long = format!("view-secret:dev_2301:aa01:telegram:{}", "_2f".repeat(400));
        write(&folder, &long, Some(b"auth key")).unwrap();
        assert_eq!(read(&folder, &long), Ok(Some(b"auth key".to_vec())));
        let _ = std::fs::remove_dir_all(folder);
    }
}
