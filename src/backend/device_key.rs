//! This device's key for a network: made the first time the device meets
//! the network, kept by the OS — Keychain on macOS, Credential Manager on
//! Windows, Secret Service on Linux — and never shown or typed. No password,
//! no recovery phrase: a lost device's key is not recovered, the ACCOUNT is
//! (another device, a passkey or a recovery key adds the new device's key).
//!
//! On macOS the keys live in the data protection keychain, this device
//! only, never synchronized. One item there is behind Touch ID (the login
//! password on a Mac without it): the vault key, which every network's key
//! is sealed under ([`Sealed`]), so the keys themselves are locked, not a
//! check in front of them. That item is the only read that asks: a run's
//! first read of it asks, every later read rides that answer ([`Prompt`]),
//! and only a refusal or Lock makes the next read ask again, however many
//! networks the device holds. A key an earlier build kept behind Touch ID
//! on its own is sealed once and its item deleted. A key the file keychain kept for
//! an earlier build moves there once; only once it is kept there is the
//! file keychain's item overwritten with [`MOVED`], which is never a key.
//! A build that can't reach the keychain (one from before, a rollback, a
//! local build) then refuses instead of making this Mac a second device.
//!
//! A store that errors is never taken for an empty one. Locked, a prompt
//! dismissed or denied, Touch ID cancelled, two entries, no keyring running
//! at all: each is a sentence on the key screen, and no key is made or kept
//! over the one the store may hold. Only "nothing here" lets a key be made,
//! and a key is only ever kept where nothing is.
//!
//! Where the OS keeps nothing (a headless Linux with no Secret Service
//! running), `DUCKTAPE_DEVICE_KEY_STORE=file` keeps the key in a file only
//! this user can read, the way an ssh key without a passphrase is (tests,
//! the qa rig). A file kept by an earlier build is still read when the
//! store answers that it holds nothing.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use commonware_codec::{Copying, DecodeExt as _, Encode as _};
use commonware_cryptography::{Signer as _, ed25519};
use ducktape_host::contract::{KeyKind, KeyLevel, NetworkKeys};
use ducktape_host::locale::{Both, Phrase, phrase};
use zeroize::Zeroizing;

const SERVICE: &str = "dev.ducktape.app";

const MOVED: &[u8] = b"moved to the data protection keychain";

const NOT_FOUND: i32 = -25300;
const DUPLICATE: i32 = -25299;
const NOT_ENTITLED: i32 = -34018;
const CANCELLED: i32 = -128;
const AUTH_FAILED: i32 = -25293;
const LOCKED: i32 = -25308;

pub(crate) fn file_only() -> bool {
    cfg!(test) || std::env::var("DUCKTAPE_DEVICE_KEY_STORE").is_ok_and(|store| store == "file")
}

pub(crate) fn os_store() -> Result<(), keyring::Error> {
    if keyring::get_default_store().is_none() {
        keyring::set_default_store(platform_store()?);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn platform_store() -> keyring::Result<std::sync::Arc<keyring::CredentialStore>> {
    let store: std::sync::Arc<keyring::CredentialStore> =
        apple_native_keyring_store::keychain::Store::new()?;
    Ok(store)
}

#[cfg(windows)]
fn platform_store() -> keyring::Result<std::sync::Arc<keyring::CredentialStore>> {
    let store: std::sync::Arc<keyring::CredentialStore> =
        windows_native_keyring_store::Store::new()?;
    Ok(store)
}

#[cfg(target_os = "linux")]
fn platform_store() -> keyring::Result<std::sync::Arc<keyring::CredentialStore>> {
    let store: std::sync::Arc<keyring::CredentialStore> =
        zbus_secret_service_keyring_store::Store::new()?;
    Ok(store)
}

trait Keychain {
    fn copy(&self) -> Result<Zeroizing<Vec<u8>>, i32>;
    fn find(&self) -> Result<(), i32>;
    fn add(&self, seed: &[u8]) -> Result<(), i32>;
    fn delete(&self) -> Result<(), i32>;
}

/// One network's key on a Mac: sealed under the vault key, the one item behind Touch ID, and kept
/// beside it asking nothing; `before` is where an earlier build kept it behind Touch ID on its own.
#[cfg(any(target_os = "macos", test))]
struct Sealed {
    vault: Box<dyn Keychain>,
    sealed: Box<dyn Keychain>,
    before: Box<dyn Keychain>,
    question: Option<Prompt>,
}

#[cfg(any(target_os = "macos", test))]
const UNREADABLE: i32 = -26275;

#[cfg(any(target_os = "macos", test))]
const NONCE: usize = 12;

#[cfg(any(target_os = "macos", test))]
impl Sealed {
    fn vault_key(
        &self,
        read: impl FnOnce() -> Result<Zeroizing<Vec<u8>>, i32>,
    ) -> Result<Zeroizing<Vec<u8>>, i32> {
        match &self.question {
            Some(question) => question.vault_key(read),
            None => read(),
        }
    }

    fn made_vault_key(&self) -> Result<Zeroizing<Vec<u8>>, i32> {
        self.vault_key(|| {
            match self.vault.copy() {
                Err(NOT_FOUND) => {}
                read => return read,
            }
            let vault_key = Zeroizing::new(new_seed().to_vec());
            match self.vault.add(&vault_key) {
                Ok(()) => Ok(vault_key),
                Err(DUPLICATE) => self.vault.copy(),
                Err(status) => Err(status),
            }
        })
    }

    fn seal(&self, seed: &[u8]) -> Result<(), i32> {
        let vault_key = self.made_vault_key()?;
        self.sealed.add(&sealed_box(&vault_key, seed)?)
    }
}

#[cfg(any(target_os = "macos", test))]
impl Keychain for Sealed {
    fn copy(&self) -> Result<Zeroizing<Vec<u8>>, i32> {
        match self.sealed.copy() {
            Ok(sealed) => {
                let vault_key = self.vault_key(|| match self.vault.copy() {
                    Err(NOT_FOUND) => Err(UNREADABLE),
                    read => read,
                })?;
                return opened_box(&vault_key, &sealed);
            }
            Err(NOT_FOUND) => {}
            Err(status) => return Err(status),
        }
        let seed = self.before.copy()?;
        self.seal(&seed)?;
        match self.before.delete() {
            Ok(()) | Err(NOT_FOUND) => Ok(seed),
            Err(status) => Err(status),
        }
    }

    fn find(&self) -> Result<(), i32> {
        match self.sealed.find() {
            Err(NOT_FOUND) => self.before.find(),
            found => found,
        }
    }

    fn add(&self, seed: &[u8]) -> Result<(), i32> {
        match self.before.find() {
            Ok(()) | Err(LOCKED) => return Err(DUPLICATE),
            Err(NOT_FOUND) => {}
            Err(status) => return Err(status),
        }
        self.seal(seed)
    }

    fn delete(&self) -> Result<(), i32> {
        match (self.sealed.delete(), self.before.delete()) {
            (Err(NOT_FOUND), Err(NOT_FOUND)) => Err(NOT_FOUND),
            (Ok(()) | Err(NOT_FOUND), Ok(()) | Err(NOT_FOUND)) => Ok(()),
            (Err(status), _) | (_, Err(status)) => Err(status),
        }
    }
}

#[cfg(any(target_os = "macos", test))]
fn cipher(vault_key: &[u8]) -> Result<chacha20poly1305::ChaCha20Poly1305, i32> {
    use chacha20poly1305::aead::KeyInit as _;
    chacha20poly1305::ChaCha20Poly1305::new_from_slice(vault_key).map_err(|_| UNREADABLE)
}

#[cfg(any(target_os = "macos", test))]
fn sealed_box(vault_key: &[u8], seed: &[u8]) -> Result<Vec<u8>, i32> {
    use chacha20poly1305::aead::Aead as _;
    use rand::RngCore as _;
    let mut nonce = [0u8; NONCE];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let sealed = cipher(vault_key)?
        .encrypt(chacha20poly1305::Nonce::from_slice(&nonce), seed)
        .map_err(|_| UNREADABLE)?;
    Ok([nonce.as_slice(), &sealed].concat())
}

#[cfg(any(target_os = "macos", test))]
fn opened_box(vault_key: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, i32> {
    use chacha20poly1305::aead::Aead as _;
    let (nonce, sealed) = sealed.split_at_checked(NONCE).ok_or(UNREADABLE)?;
    cipher(vault_key)?
        .decrypt(chacha20poly1305::Nonce::from_slice(nonce), sealed)
        .map(Zeroizing::new)
        .map_err(|_| UNREADABLE)
}

type Stores = Option<(Option<Box<dyn Keychain>>, keyring::Entry)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyOpen {
    Made,
    Held,
}

/// The app's one Touch ID question: the context the one Touch ID item is read under and the vault
/// key that read opened, held until it is refused or locked.
#[derive(Clone)]
pub(crate) struct Prompt(Arc<Question>);

struct Question {
    #[cfg(target_os = "macos")]
    context: keychain::Context,
    spent: std::sync::atomic::AtomicBool,
    vault_key: std::sync::Mutex<Option<Zeroizing<Vec<u8>>>>,
}

impl Question {
    fn held_vault_key(&self) -> std::sync::MutexGuard<'_, Option<Zeroizing<Vec<u8>>>> {
        self.vault_key
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Where the app's one question stands: none yet, or the one every read rides.
struct Standing(std::sync::Mutex<Option<Prompt>>);

static STANDING: Standing = Standing::none();

impl Standing {
    const fn none() -> Self {
        Self(std::sync::Mutex::new(None))
    }

    fn question(&self) -> Prompt {
        let mut standing = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let spent = standing.as_ref().is_some_and(Prompt::spent);
        if spent {
            *standing = None;
        }
        standing.get_or_insert_with(Prompt::new).clone()
    }

    fn end(&self) {
        let ended = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(ended) = ended {
            ended.end();
        }
    }
}

impl Prompt {
    pub(crate) fn standing() -> Self {
        STANDING.question()
    }

    pub(crate) fn end_standing() {
        STANDING.end();
    }

    fn new() -> Self {
        Self(Arc::new(Question {
            #[cfg(target_os = "macos")]
            context: keychain::Context::new(),
            spent: std::sync::atomic::AtomicBool::new(false),
            vault_key: std::sync::Mutex::new(None),
        }))
    }

    fn spent(&self) -> bool {
        self.0.spent.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[cfg(any(target_os = "macos", test))]
    fn refuse(&self) {
        self.0
            .spent
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    #[cfg(any(target_os = "macos", test))]
    fn vault_key(
        &self,
        read: impl FnOnce() -> Result<Zeroizing<Vec<u8>>, i32>,
    ) -> Result<Zeroizing<Vec<u8>>, i32> {
        let opened = self.0.held_vault_key().clone();
        if let Some(vault_key) = opened {
            return Ok(vault_key);
        }
        let vault_key = read()?;
        let mut held = self.0.held_vault_key();
        if !self.spent() {
            *held = Some(vault_key.clone());
        }
        Ok(vault_key)
    }

    fn end(&self) {
        self.0
            .spent
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.0.held_vault_key().take();
        #[cfg(target_os = "macos")]
        self.0.context.invalidate();
    }
}

pub(crate) async fn turn() -> futures::lock::MutexGuard<'static, ()> {
    static TURN: std::sync::LazyLock<futures::lock::Mutex<()>> =
        std::sync::LazyLock::new(|| futures::lock::Mutex::new(()));
    TURN.lock().await
}

fn stores(
    keyring: &str,
    kind: KeyKind,
    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))] prompt: Option<&Prompt>,
) -> Result<Stores, Phrase> {
    if file_only() {
        return Ok(None);
    }
    let home = ducktape_home::root().map_err(super::no_home)?;
    let name = match kind {
        KeyKind::Ed25519 => "device-key",
        KeyKind::MlDsa65 => "device-key-mldsa65",
    };
    let account = format!("{name}:{}:{keyring}", home.display());
    os_store().map_err(refused)?;
    let entry = keyring::Entry::new(SERVICE, &account).map_err(refused)?;
    #[cfg(target_os = "macos")]
    let keychain: Option<Box<dyn Keychain>> = Some(Box::new(Sealed {
        vault: Box::new(keychain::Item::new(
            SERVICE,
            format!("device-key-vault:{}", home.display()),
            keychain::Access::TouchId(prompt.cloned()),
        )),
        sealed: Box::new(keychain::Item::new(
            SERVICE,
            format!("sealed-{account}"),
            keychain::Access::WhenUnlocked,
        )),
        before: Box::new(keychain::Item::new(
            SERVICE,
            account,
            keychain::Access::TouchId(Some(Prompt::new())),
        )),
        question: prompt.cloned(),
    }));
    #[cfg(not(target_os = "macos"))]
    let keychain = None;
    Ok(Some((keychain, entry)))
}

fn split(stores: &Stores) -> (Option<&dyn Keychain>, Option<&keyring::Entry>) {
    stores.as_ref().map_or((None, None), |(keychain, entry)| {
        (keychain.as_deref(), Some(entry))
    })
}

pub(crate) fn forget(keyring: &str) -> Result<bool, Phrase> {
    let mut held = false;
    for kind in [KeyKind::Ed25519, KeyKind::MlDsa65] {
        let stores = stores(keyring, kind, None)?;
        let (keychain, entry) = split(&stores);
        held |= forget_in(keychain, entry)?;
    }
    Ok(held)
}

fn forget_in(
    keychain: Option<&dyn Keychain>,
    entry: Option<&keyring::Entry>,
) -> Result<bool, Phrase> {
    let in_keychain = match keychain.map(|keychain| keychain.delete()) {
        Some(Ok(())) => true,
        None | Some(Err(NOT_FOUND)) => false,
        Some(Err(status)) => return Err(keychain_refused(status)),
    };
    let in_keyring = match entry.map(keyring::Entry::delete_credential) {
        Some(Ok(())) => true,
        None | Some(Err(keyring::Error::NoEntry)) => false,
        Some(Err(error)) => return Err(refused(error)),
    };
    Ok(in_keychain || in_keyring)
}

fn kept(entry: &keyring::Entry) -> Result<Option<Zeroizing<Vec<u8>>>, Phrase> {
    match entry.get_secret() {
        Ok(seed) => Ok(Some(Zeroizing::new(seed))),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(refused(error)),
    }
}

pub(crate) fn reset_failed_store(error: &keyring::Error) {
    let platform_failed = matches!(error, keyring::Error::PlatformFailure(_));
    if platform_failed {
        keyring::unset_default_store();
    }
}

pub(crate) fn refused(error: keyring::Error) -> Phrase {
    reset_failed_store(&error);
    tracing::info!(target: "ducktape::keys", %error, "OS key store refused");
    let (no_keyring, no_keyring_ko) = match cfg!(target_os = "linux") {
        true => (
            " If this device has no keyring, start the app with DUCKTAPE_DEVICE_KEY_STORE=file to keep its key in a file.",
            " 이 기기에 키링이 없으면 DUCKTAPE_DEVICE_KEY_STORE=file로 앱을 시작해 키를 파일에 보관하세요.",
        ),
        false => ("", ""),
    };
    match error {
        keyring::Error::NoStorageAccess(_) => phrase(
            format!(
                "The system's key store is locked or has no keyring yet. Unlock it or make one, then try again.{no_keyring}"
            ),
            format!(
                "시스템 키 저장소가 잠겨 있거나 아직 키링이 없습니다. 잠금을 풀거나 키링을 만든 뒤 다시 시도하세요.{no_keyring_ko}"
            ),
        ),
        keyring::Error::Ambiguous(_) => phrase(
            format!(
                "The system's key store holds more than one {SERVICE} key for this network, so none is used. Remove the one this device doesn't use, then try again."
            ),
            format!(
                "시스템 키 저장소에 이 네트워크의 {SERVICE} 키가 둘 이상 있어 어느 것도 쓰지 않았습니다. 이 기기가 쓰지 않는 키를 지운 뒤 다시 시도하세요."
            ),
        ),
        _ => phrase(
            format!(
                "The system's key store said no or didn't answer. If it asks, allow this app, then try again.{no_keyring}"
            ),
            format!(
                "시스템 키 저장소가 거부했거나 응답하지 않았습니다. 물어보면 이 앱을 허용한 뒤 다시 시도하세요.{no_keyring_ko}"
            ),
        ),
    }
}

fn keychain_refused(status: i32) -> Phrase {
    tracing::info!(target: "ducktape::keys", status, "data protection keychain refused");
    match status {
        CANCELLED => phrase(
            "Unlocking this device's key was cancelled. Try again, and confirm with Touch ID or your password.",
            "이 기기의 키 잠금 해제를 취소했습니다. 다시 시도해 Touch ID나 암호로 확인하세요.",
        ),
        AUTH_FAILED => phrase(
            "Touch ID or the password didn't match, so this device's key stayed locked. Try again.",
            "Touch ID나 암호가 맞지 않아 이 기기의 키가 잠긴 채로 있습니다. 다시 시도하세요.",
        ),
        LOCKED => phrase(
            "macOS didn't let this app ask for Touch ID or your password. If this Mac is locked, unlock it, then try again.",
            "macOS가 이 앱이 Touch ID나 암호를 묻지 못하게 했습니다. 이 Mac이 잠겨 있으면 잠금을 푼 뒤 다시 시도하세요.",
        ),
        _ => phrase(
            "The system's key store said no or didn't answer. Try again.",
            "시스템 키 저장소가 거부했거나 응답하지 않았습니다. 다시 시도하세요.",
        ),
    }
}

const DAMAGED: Both<&'static str> = Both::new(
    "this device's key is damaged",
    "이 기기의 키가 손상되었습니다.",
);
const ANOTHER_KEY: Both<&'static str> = Both::new(
    "this device already keeps another key for this network",
    "이 기기에는 이 네트워크의 다른 키가 이미 있습니다.",
);

fn file(keyring: &str, kind: KeyKind) -> Result<PathBuf, Phrase> {
    let name = match kind {
        KeyKind::Ed25519 => "device.key",
        KeyKind::MlDsa65 => "device-mldsa65.key",
    };
    Ok(super::keystore_root(keyring)?.join(name))
}

fn decode(seed: &[u8]) -> Result<ed25519::PrivateKey, Phrase> {
    ed25519::PrivateKey::decode(Copying(seed)).map_err(|_| DAMAGED.into())
}

fn open(
    keyring: &str,
    legacy: bool,
    prompt: &Prompt,
) -> Result<Option<ed25519::PrivateKey>, Phrase> {
    #[cfg(test)]
    tests::opened_on(keyring, prompt);
    let stores = stores(keyring, KeyKind::Ed25519, Some(prompt))?;
    let (keychain, entry) = split(&stores);
    open_in(keychain, entry, &file(keyring, KeyKind::Ed25519)?, legacy)
}

fn open_mldsa(
    keyring: &str,
    prompt: &Prompt,
    open: KeyOpen,
) -> Result<Option<mldsa::SigningKey>, Phrase> {
    let stores = stores(keyring, KeyKind::MlDsa65, Some(prompt))?;
    let (keychain, entry) = split(&stores);
    let seed = open_seed_in(keychain, entry, &file(keyring, KeyKind::MlDsa65)?, open)?;
    Ok(seed.map(|seed| mldsa::SigningKey::from_seed(&seed)))
}

fn signer(key: impl noded_client::Signer + 'static) -> Arc<dyn noded_client::Signer> {
    Arc::new(key)
}

pub(crate) fn open_all(keyring: &str, prompt: &Prompt) -> Result<NetworkKeys, Phrase> {
    Ok(NetworkKeys {
        classical: open(keyring, true, prompt)?.map(signer),
        moved: open_mldsa(keyring, prompt, KeyOpen::Held)?.map(signer),
    })
}

pub(crate) fn make(
    keyring: &str,
    kind: KeyKind,
    prompt: &Prompt,
) -> Result<Option<Arc<dyn noded_client::Signer>>, Phrase> {
    match kind {
        KeyKind::Ed25519 => Ok(open(keyring, super::key_exists(keyring), prompt)?.map(signer)),
        KeyKind::MlDsa65 => Ok(open_mldsa(keyring, prompt, KeyOpen::Made)?.map(signer)),
    }
}

fn open_seed_in(
    keychain: Option<&dyn Keychain>,
    entry: Option<&keyring::Entry>,
    file: &Path,
    open: KeyOpen,
) -> Result<Option<Zeroizing<[u8; 32]>>, Phrase> {
    let keychain = match keychain {
        Some(keychain) => match keychain.copy() {
            Ok(seed) => return seed_of(&seed).map(Some),
            Err(NOT_FOUND) => Some(keychain),
            Err(NOT_ENTITLED) => None,
            Err(status) => return Err(keychain_refused(status)),
        },
        None => None,
    };
    let held = match entry {
        Some(entry) => kept(entry)?,
        None => read_file(file)?,
    };
    if let Some(seed) = held {
        return seed_of(&seed).map(Some);
    }
    if open == KeyOpen::Held {
        return Ok(None);
    }
    let seed = new_seed();
    if let Some(keychain) = keychain {
        match keychain.add(seed.as_slice()) {
            Ok(()) => return Ok(Some(seed)),
            Err(NOT_ENTITLED) => {}
            Err(DUPLICATE) => {
                return seed_of(&keychain.copy().map_err(keychain_refused)?).map(Some);
            }
            Err(status) => return Err(keychain_refused(status)),
        }
    }
    match entry {
        Some(entry) => entry.set_secret(seed.as_slice()).map_err(refused)?,
        None => save_file(file, seed.as_slice())?,
    }
    Ok(Some(seed))
}

fn seed_of(bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, Phrase> {
    let seed: [u8; 32] = bytes.try_into().map_err(|_| Phrase::from(DAMAGED))?;
    Ok(Zeroizing::new(seed))
}

fn new_seed() -> Zeroizing<[u8; 32]> {
    use rand::RngCore as _;
    let mut seed = Zeroizing::new([0u8; 32]);
    rand::rngs::OsRng.fill_bytes(seed.as_mut_slice());
    seed
}

fn read_file(path: &Path) -> Result<Option<Zeroizing<Vec<u8>>>, Phrase> {
    match std::fs::read(path) {
        Ok(seed) => Ok(Some(Zeroizing::new(seed))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(phrase(
            format!("this device's key could not be read: {error}"),
            format!("이 기기의 키를 읽지 못했습니다: {error}"),
        )),
    }
}

fn open_in(
    keychain: Option<&dyn Keychain>,
    entry: Option<&keyring::Entry>,
    file: &Path,
    legacy: bool,
) -> Result<Option<ed25519::PrivateKey>, Phrase> {
    let keychain = match keychain {
        Some(keychain) => match keychain.copy() {
            Ok(seed) => return decode(&seed).map(Some),
            Err(NOT_FOUND) => Some(keychain),
            Err(NOT_ENTITLED) => None,
            Err(status) => return Err(keychain_refused(status)),
        },
        None => None,
    };
    match load_in(entry, file)? {
        Some(key) => match keychain {
            Some(keychain) => move_in(keychain, entry, key).map(Some),
            None => Ok(Some(key)),
        },
        None if legacy => Ok(None),
        None => mint(keychain, entry, file).map(Some),
    }
}

fn move_in(
    keychain: &dyn Keychain,
    entry: Option<&keyring::Entry>,
    key: ed25519::PrivateKey,
) -> Result<ed25519::PrivateKey, Phrase> {
    match keychain.add(&Zeroizing::new(key.encode().to_vec())) {
        Ok(()) => {}
        Err(NOT_ENTITLED) => return Ok(key),
        Err(DUPLICATE) => return decode(&keychain.copy().map_err(keychain_refused)?),
        Err(status) => {
            tracing::info!(target: "ducktape::keys", status, "data protection keychain refused the move");
            let (unlock, unlock_ko) = match status {
                LOCKED => (" Unlock this Mac first.", " 먼저 이 Mac의 잠금을 푸세요."),
                _ => ("", ""),
            };
            return Err(phrase(
                format!(
                    "This device's key couldn't move behind Touch ID, so it stays safe where it was; the move is tried again next time.{unlock}"
                ),
                format!(
                    "이 기기의 키를 Touch ID 뒤로 옮기지 못해 원래 자리에 안전하게 두었습니다. 다음에 다시 옮겨 봅니다.{unlock_ko}"
                ),
            ));
        }
    }
    if let Some(entry) = entry {
        entry.set_secret(MOVED).map_err(|error| {
            tracing::info!(target: "ducktape::keys", %error, "the file keychain's copy of a moved key was not marked");
            phrase(
                "This device's key moved behind Touch ID, but its old copy in the login keychain couldn't be marked as moved, so the key is safe in both places. Try again to open it.",
                "이 기기의 키를 Touch ID 뒤로 옮겼지만, 로그인 키체인에 있던 사본에 옮겼다는 표시를 하지 못했습니다. 키는 두 곳에 안전하게 있습니다. 다시 시도해 여세요.",
            )
        })?;
    }
    Ok(key)
}

fn add(keychain: &dyn Keychain, key: &ed25519::PrivateKey) -> Result<bool, Phrase> {
    match keychain.add(&Zeroizing::new(key.encode().to_vec())) {
        Ok(()) => Ok(true),
        Err(NOT_ENTITLED) => Ok(false),
        Err(DUPLICATE) => match decode(&keychain.copy().map_err(keychain_refused)?)? {
            kept if kept.public_key() == key.public_key() => Ok(true),
            _ => Err(ANOTHER_KEY.into()),
        },
        Err(status) => Err(keychain_refused(status)),
    }
}

fn load_in(
    entry: Option<&keyring::Entry>,
    file: &Path,
) -> Result<Option<ed25519::PrivateKey>, Phrase> {
    if let Some(entry) = entry
        && let Some(seed) = kept(entry)?
    {
        if *seed == MOVED {
            return Err(phrase(
                "This device's key is kept behind Touch ID by the installed Ducktape; this build can't open it.",
                "이 기기의 키는 설치된 Ducktape가 Touch ID 뒤에 보관하고 있어, 이 빌드에서는 열 수 없습니다.",
            ));
        }
        return decode(&seed).map(Some);
    }
    load_file(file)
}

fn load_file(path: &Path) -> Result<Option<ed25519::PrivateKey>, Phrase> {
    match read_file(path)? {
        Some(seed) => decode(&seed).map(Some),
        None => Ok(None),
    }
}

pub(crate) fn save(keyring: &str, key: &ed25519::PrivateKey) -> Result<(), Phrase> {
    let stores = stores(keyring, KeyKind::Ed25519, Some(&Prompt::standing()))?;
    let (keychain, entry) = split(&stores);
    save_in(keychain, entry, &file(keyring, KeyKind::Ed25519)?, key)
}

fn save_in(
    keychain: Option<&dyn Keychain>,
    entry: Option<&keyring::Entry>,
    file: &Path,
    key: &ed25519::PrivateKey,
) -> Result<(), Phrase> {
    match load_in(entry, file)? {
        Some(kept) if kept.public_key() == key.public_key() => return Ok(()),
        Some(_) => return Err(ANOTHER_KEY.into()),
        None => {}
    }
    if let Some(keychain) = keychain
        && add(keychain, key)?
    {
        return Ok(());
    }
    let seed = Zeroizing::new(key.encode().to_vec());
    match entry {
        Some(entry) => entry.set_secret(&seed).map_err(refused),
        None => save_file(file, &seed),
    }
}

fn save_file(path: &Path, seed: &[u8]) -> Result<(), Phrase> {
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| noded_client::fs::atomic_write(path, seed, true))
        .map_err(|error| {
            phrase(
                format!("this device's key could not be kept: {error}"),
                format!("이 기기의 키를 보관하지 못했습니다: {error}"),
            )
        })
}

fn mint(
    keychain: Option<&dyn Keychain>,
    entry: Option<&keyring::Entry>,
    file: &Path,
) -> Result<ed25519::PrivateKey, Phrase> {
    let key = decode(new_seed().as_slice())?;
    save_in(keychain, entry, file, &key)?;
    Ok(key)
}

pub(crate) fn level(keyring: &str, kind: KeyKind) -> Result<KeyLevel, Phrase> {
    match stores(keyring, kind, None)? {
        Some((keychain, _)) => level_in(keychain.as_deref()),
        None => Ok(KeyLevel::File),
    }
}

fn level_in(keychain: Option<&dyn Keychain>) -> Result<KeyLevel, Phrase> {
    let Some(keychain) = keychain else {
        return Ok(KeyLevel::OsKeyring);
    };
    match keychain.find() {
        Ok(()) | Err(LOCKED) => Ok(KeyLevel::Keychain),
        Err(NOT_FOUND | NOT_ENTITLED) => Ok(KeyLevel::OsKeyring),
        Err(status) => Err(keychain_refused(status)),
    }
}

#[cfg(target_os = "macos")]
mod keychain {
    use core_foundation::base::{CFType, TCFType as _, kCFAllocatorDefault};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::data::CFData;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::{CFString, CFStringRef};
    use ducktape_host::locale::Both;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send, msg_send_id};
    use objc2_foundation::NSString;
    use security_framework_sys::access_control::{
        SecAccessControlCreateWithFlags, kSecAccessControlUserPresence,
        kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
    };
    use security_framework_sys::base::errSecParam;
    use security_framework_sys::item::{
        kSecAttrAccessControl, kSecAttrAccessGroup, kSecAttrAccount, kSecAttrService,
        kSecAttrSynchronizable, kSecClass, kSecClassGenericPassword, kSecReturnAttributes,
        kSecReturnData, kSecUseAuthenticationContext, kSecUseAuthenticationUI,
        kSecUseDataProtectionKeychain, kSecValueData,
    };
    use security_framework_sys::keychain_item::{SecItemAdd, SecItemCopyMatching, SecItemDelete};
    use zeroize::Zeroizing;

    const RELEASE_SIGNING_TEAM: &str = "8464KRUNQG";

    #[link(name = "LocalAuthentication", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecUseAuthenticationUIFail: CFStringRef;
    }

    const REASON: Both<&'static str> = Both::new(
        "open this device's keys for your networks",
        "이 기기에 있는 네트워크 키 열기",
    );

    /// The app's `LAContext`: its one question, and every read its answer allows.
    pub(super) struct Context {
        context: Retained<AnyObject>,
    }

    // SAFETY: LocalAuthentication lets an LAContext be evaluated, read and invalidated from any thread
    unsafe impl Send for Context {}
    // SAFETY: as above
    unsafe impl Sync for Context {}

    impl Context {
        pub(super) fn new() -> Self {
            // SAFETY: `LAContext` is linked above; `new` is its own
            let context: Retained<AnyObject> = unsafe { msg_send_id![class!(LAContext), new] };
            let reason = NSString::from_str(REASON.of(crate::os::tongue()));
            // SAFETY: LAContext's own setter
            let () = unsafe { msg_send![&*context, setLocalizedReason: &*reason] };
            Self { context }
        }

        pub(super) fn invalidate(&self) {
            // SAFETY: LAContext's own `invalidate`
            let () = unsafe { msg_send![&*self.context, invalidate] };
        }

        fn cf_type(&self) -> CFType {
            // SAFETY: an Objective-C object is a CF type; CF retains it here
            unsafe { CFType::wrap_under_get_rule(Retained::as_ptr(&self.context).cast()) }
        }
    }

    /// Who an item asks before it is read: the person, by Touch ID, on the run's one question; or
    /// no one while this Mac is unlocked.
    pub(super) enum Access {
        TouchId(Option<super::Prompt>),
        WhenUnlocked,
    }

    pub(super) struct Item {
        service: String,
        account: String,
        access: Access,
    }

    impl Item {
        pub(super) fn new(service: &str, account: String, access: Access) -> Self {
            Self {
                service: service.to_owned(),
                account,
                access,
            }
        }

        fn attributes(&self) -> Result<CFType, i32> {
            // SAFETY: the Security framework's constant keys and value
            self.matching(unsafe {
                [
                    (kSecReturnAttributes, CFBoolean::true_value().into_CFType()),
                    (
                        kSecUseAuthenticationUI,
                        CFString::wrap_under_get_rule(kSecUseAuthenticationUIFail).into_CFType(),
                    ),
                ]
            })
        }

        fn query<const N: usize>(
            &self,
            more: [(CFStringRef, CFType); N],
        ) -> CFDictionary<CFString, CFType> {
            let group = format!("{RELEASE_SIGNING_TEAM}.{}", super::SERVICE);
            // SAFETY: each key and the class are the Security framework's
            // constant strings
            let pairs: Vec<_> = unsafe {
                [
                    (
                        kSecClass,
                        CFString::wrap_under_get_rule(kSecClassGenericPassword).into_CFType(),
                    ),
                    (kSecAttrService, CFString::new(&self.service).into_CFType()),
                    (kSecAttrAccount, CFString::new(&self.account).into_CFType()),
                    (kSecAttrAccessGroup, CFString::new(&group).into_CFType()),
                    (
                        kSecUseDataProtectionKeychain,
                        CFBoolean::true_value().into_CFType(),
                    ),
                    (
                        kSecAttrSynchronizable,
                        CFBoolean::false_value().into_CFType(),
                    ),
                ]
            }
            .into_iter()
            .chain(more)
            .map(|(key, value)| (unsafe { CFString::wrap_under_get_rule(key) }, value))
            .collect();
            CFDictionary::from_CFType_pairs(&pairs)
        }

        fn matching<const N: usize>(
            &self,
            more: [(CFStringRef, CFType); N],
        ) -> Result<CFType, i32> {
            let query = self.query(more);
            let mut found = std::ptr::null();
            // SAFETY: a well-formed query; `found` is ours to release
            status(unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut found) })?;
            if found.is_null() {
                return Err(errSecParam);
            }
            Ok(unsafe { CFType::wrap_under_create_rule(found) })
        }
    }

    impl Item {
        fn read(&self) -> Result<CFType, i32> {
            // SAFETY: the Security framework's constant key
            self.matching(unsafe { [(kSecReturnData, CFBoolean::true_value().into_CFType())] })
        }

        fn asked(&self, prompt: &super::Prompt) -> Result<CFType, i32> {
            match self.attributes() {
                Ok(_) | Err(super::LOCKED) => {}
                Err(status) => return Err(status),
            }
            // SAFETY: the Security framework's constant keys
            let found = self.matching(unsafe {
                [
                    (kSecReturnData, CFBoolean::true_value().into_CFType()),
                    (kSecUseAuthenticationContext, prompt.0.context.cf_type()),
                ]
            });
            found.inspect_err(|_| prompt.refuse())
        }
    }

    impl super::Keychain for Item {
        fn copy(&self) -> Result<Zeroizing<Vec<u8>>, i32> {
            let found = match &self.access {
                Access::TouchId(prompt) => self.asked(prompt.as_ref().ok_or(errSecParam)?)?,
                Access::WhenUnlocked => self.read()?,
            };
            let seed = found.downcast_into::<CFData>().ok_or(errSecParam)?;
            Ok(Zeroizing::new(seed.bytes().to_vec()))
        }

        fn find(&self) -> Result<(), i32> {
            self.attributes().map(drop)
        }

        fn add(&self, seed: &[u8]) -> Result<(), i32> {
            let access = protection(&self.access)?;
            // SAFETY: the Security framework's constant keys
            let query = unsafe {
                self.query([
                    (kSecAttrAccessControl, access),
                    (kSecValueData, CFData::from_buffer(seed).into_CFType()),
                ])
            };
            // SAFETY: a well-formed item; no result asked for
            status(unsafe { SecItemAdd(query.as_concrete_TypeRef(), std::ptr::null_mut()) })
        }

        fn delete(&self) -> Result<(), i32> {
            let query = self.query([]);
            // SAFETY: a well-formed query naming this one item
            status(unsafe { SecItemDelete(query.as_concrete_TypeRef()) })
        }
    }

    fn protection(access: &Access) -> Result<CFType, i32> {
        let flags = match access {
            Access::TouchId(_) => kSecAccessControlUserPresence,
            Access::WhenUnlocked => 0,
        };
        // SAFETY: a constant protection class and flags; a null answer
        // is the failure
        let access = unsafe {
            SecAccessControlCreateWithFlags(
                kCFAllocatorDefault,
                kSecAttrAccessibleWhenUnlockedThisDeviceOnly.cast(),
                flags,
                std::ptr::null_mut(),
            )
        };
        if access.is_null() {
            return Err(errSecParam);
        }
        // SAFETY: created above, ours to release
        Ok(unsafe { CFType::wrap_under_create_rule(access.cast()) })
    }

    fn status(code: i32) -> Result<(), i32> {
        match code {
            0 => Ok(()),
            code => Err(code),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    fn english(said: Phrase) -> String {
        said.of(ducktape_host::locale::Tongue::English).to_string()
    }

    #[test]
    fn the_release_signature_grants_the_keychain_group_the_device_key_is_kept_in() {
        let signing = include_str!("../../ops/sign-app-macos.sh");
        let group = format!("keychain_group=\"$team.{SERVICE}\"");
        assert!(signing.contains(&group));
        assert!(signing.contains("-c \"Add :keychain-access-groups:0 string $keychain_group\""));
    }

    #[cfg(target_os = "linux")]
    mod restart;

    static OPENED: std::sync::Mutex<Vec<(String, std::thread::ThreadId, usize)>> =
        std::sync::Mutex::new(Vec::new());

    pub(super) fn opened_on(keyring: &str, prompt: &Prompt) {
        let question = Arc::as_ptr(&prompt.0) as usize;
        OPENED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((keyring.to_owned(), std::thread::current().id(), question));
    }

    fn asked_under(keyring: &str) -> usize {
        let opened = OPENED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let asked = opened.iter().rev().find(|(ring, _, _)| ring == keyring);
        asked
            .map(|(_, _, question)| *question)
            .expect("the keyring was opened")
    }

    #[test]
    fn two_networks_opened_by_the_desktop_ride_one_question() {
        use ducktape_host::contract::OsServices as _;
        let os = crate::os::DesktopOs::new().unwrap();
        let open = |keyring: &str| {
            let opened = rt::task::handle().block_on(os.network_keys(keyring));
            assert!(opened.is_ok(), "{keyring} did not open");
            asked_under(keyring)
        };
        let first = open("one-question-first-network");
        assert_eq!(
            open("one-question-second-network"),
            first,
            "a second network asked the person again"
        );
    }

    #[test]
    fn a_question_stands_until_it_is_refused_or_locked() {
        let same = |a: &Prompt, b: &Prompt| Arc::ptr_eq(&a.0, &b.0);
        let standing = Standing::none();
        let first = standing.question();
        assert!(
            same(&standing.question(), &first),
            "a standing question was asked again"
        );
        first.refuse();
        let after_refusal = standing.question();
        assert!(
            !same(&after_refusal, &first),
            "a refused question was read under again"
        );
        standing.end();
        assert!(
            !same(&standing.question(), &after_refusal),
            "a Lock left the question standing"
        );
    }

    #[test]
    fn a_key_opens_only_in_its_turn() {
        use ducktape_host::contract::OsServices as _;
        let keyring = "opened-in-its-turn";
        let read = || {
            OPENED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .any(|(ring, _, _)| ring == keyring)
        };
        let os = crate::os::DesktopOs::new().unwrap();
        let asked = rt::task::handle().block_on(turn());
        let mut open = os.make_device_key(keyring, KeyKind::Ed25519);
        let waker = futures::task::noop_waker();
        let polled = open
            .as_mut()
            .poll(&mut std::task::Context::from_waker(&waker));
        assert!(
            polled.is_pending(),
            "a key opened while another question was up"
        );
        assert!(!read(), "the store was read while another question was up");
        drop(asked);
        let opened = rt::task::handle().block_on(open);
        assert!(matches!(opened, Ok(Some(_))), "no key opened in its turn");
        assert!(read(), "the store was never read");
    }

    #[test]
    fn the_desktop_opens_its_key_off_the_thread_that_awaits_it() {
        use ducktape_host::contract::OsServices as _;
        let keyring = "opened-off-the-awaiting-thread";
        let os = crate::os::DesktopOs::new().unwrap();
        let caller = std::thread::current().id();
        let opened = rt::task::handle().block_on(os.make_device_key(keyring, KeyKind::Ed25519));
        assert!(matches!(opened, Ok(Some(_))), "no key opened");
        let on: Vec<_> = OPENED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|(ring, _, _)| ring == keyring)
            .map(|(_, on, _)| *on)
            .collect();
        assert!(!on.is_empty(), "the store was never opened");
        assert!(
            !on.contains(&caller),
            "the store was opened on the awaiting thread"
        );
    }

    #[test]
    fn a_kept_key_loads_back_the_same_and_only_its_owner_reads_it() {
        let dir =
            std::env::temp_dir().join(format!("ducktape-device-key-{}", rand::random::<u64>()));
        let path = dir.join("testkit").join("device.key");
        assert!(load_file(&path).unwrap().is_none());
        let key = decode(&[7u8; 32]).unwrap();
        save_file(&path, &key.encode()).unwrap();
        let again = load_file(&path).unwrap().expect("kept");
        assert_eq!(key.public_key(), again.public_key());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "readable by others: {mode:o}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    fn store(held: Option<&ed25519::PrivateKey>, error: Option<keyring::Error>) -> keyring::Entry {
        let mock = keyring::mock::Cred {
            specifiers: (SERVICE.into(), "device-key:test".into()),
            inner: Default::default(),
        };
        mock.inner.lock().unwrap().get_mut().secret = held.map(|key| key.encode().to_vec());
        if let Some(error) = error {
            mock.set_error(error);
        }
        keyring::Entry::new_with_credential(std::sync::Arc::new(mock))
    }

    fn held(entry: &keyring::Entry) -> Option<Vec<u8>> {
        let mock: &keyring::mock::Cred = entry.as_any().downcast_ref().unwrap();
        mock.inner.lock().unwrap().get_mut().secret.clone()
    }

    fn platform(text: &str) -> Box<dyn std::error::Error + Send + Sync> {
        text.into()
    }

    #[test]
    fn a_store_that_refuses_never_mints_and_never_writes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("testkit").join("device.key");
        let account = decode(&[3u8; 32]).unwrap();
        let refusals = [
            keyring::Error::NoStorageAccess(platform("prompt dismissed")),
            keyring::Error::PlatformFailure(platform("errSecAuthFailed")),
            keyring::Error::Ambiguous(Vec::new()),
        ];
        for refusal in refusals {
            let shown = refusal.to_string();
            let two_keys = matches!(refusal, keyring::Error::Ambiguous(_));
            let entry = store(Some(&account), Some(refusal));
            let sentence = english(open_in(None, Some(&entry), &file, false).expect_err(&shown));
            assert!(sentence.contains("try again"), "{shown}: {sentence}");
            assert_eq!(
                sentence.contains("DUCKTAPE_DEVICE_KEY_STORE=file"),
                cfg!(target_os = "linux") && !two_keys,
                "{shown}: {sentence}"
            );
            assert_eq!(
                held(&entry).as_deref(),
                Some(account.encode().as_ref()),
                "{shown}: the store's key was replaced"
            );
            assert!(!file.exists(), "{shown}: a key went to the file");
        }
    }

    #[test]
    fn a_store_that_holds_nothing_gets_one_key() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let entry = store(None, None);
        assert!(open_in(None, Some(&entry), &file, true).unwrap().is_none());
        assert!(
            held(&entry).is_none(),
            "made one beside a password-locked key"
        );
        let made = open_in(None, Some(&entry), &file, false).unwrap().unwrap();
        assert_eq!(held(&entry).as_deref(), Some(made.encode().as_ref()));
        let again = open_in(None, Some(&entry), &file, false).unwrap().unwrap();
        assert_eq!(made.public_key(), again.public_key());
        assert!(!file.exists());
    }

    #[test]
    fn a_key_is_never_kept_over_another() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let (account, other) = (decode(&[3u8; 32]).unwrap(), decode(&[4u8; 32]).unwrap());
        let entry = store(Some(&account), None);
        assert!(save_in(None, Some(&entry), &file, &other).is_err());
        assert_eq!(held(&entry).as_deref(), Some(account.encode().as_ref()));
        save_in(None, Some(&entry), &file, &account).unwrap();
        let refusing = store(
            Some(&account),
            Some(keyring::Error::NoStorageAccess(platform("locked"))),
        );
        assert!(save_in(None, Some(&refusing), &file, &other).is_err());
        assert_eq!(held(&refusing).as_deref(), Some(account.encode().as_ref()));
        save_file(&file, &account.encode()).unwrap();
        assert!(save_in(None, None, &file, &other).is_err());
        assert!(save_in(None, Some(&store(None, None)), &file, &other).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), account.encode().as_ref());
        let nothing = dir.path().join("nothing.key");
        let keychain = Fake::default();
        assert!(save_in(Some(&keychain), Some(&entry), &nothing, &other).is_err());
        assert!(keychain.held().is_none(), "kept beside the file keychain's");
        let (keychain, empty) = (Fake::holding(&account), store(None, None));
        save_in(Some(&keychain), Some(&empty), &nothing, &account).unwrap();
        assert!(save_in(Some(&keychain), Some(&empty), &nothing, &other).is_err());
        assert_eq!(keychain.held().as_deref(), Some(account.encode().as_ref()));
        assert!(held(&empty).is_none());
    }

    #[derive(Default)]
    struct Fake {
        held: std::cell::RefCell<Option<Vec<u8>>>,
        read: std::cell::Cell<Option<i32>>,
        add: Option<i32>,
        asked: std::cell::Cell<u32>,
    }

    impl Fake {
        fn holding(key: &ed25519::PrivateKey) -> Self {
            let fake = Self::default();
            fake.held.replace(Some(key.encode().to_vec()));
            fake
        }

        fn held(&self) -> Option<Vec<u8>> {
            self.held.borrow().clone()
        }
    }

    impl Keychain for Fake {
        fn copy(&self) -> Result<Zeroizing<Vec<u8>>, i32> {
            self.asked.set(self.asked.get() + 1);
            match self.read.take() {
                Some(status) => Err(status),
                None => self.held().map(Zeroizing::new).ok_or(NOT_FOUND),
            }
        }

        fn find(&self) -> Result<(), i32> {
            self.copy().map(drop)
        }

        fn add(&self, seed: &[u8]) -> Result<(), i32> {
            self.asked.set(self.asked.get() + 1);
            match (self.add, self.held()) {
                (Some(status), _) => Err(status),
                (None, Some(_)) => Err(DUPLICATE),
                (None, None) => {
                    self.held.replace(Some(seed.to_vec()));
                    Ok(())
                }
            }
        }

        fn delete(&self) -> Result<(), i32> {
            match self.held.replace(None) {
                Some(_) => Ok(()),
                None => Err(NOT_FOUND),
            }
        }
    }

    struct Shared(Rc<Fake>);

    impl Keychain for Shared {
        fn copy(&self) -> Result<Zeroizing<Vec<u8>>, i32> {
            self.0.copy()
        }

        fn find(&self) -> Result<(), i32> {
            self.0.find()
        }

        fn add(&self, seed: &[u8]) -> Result<(), i32> {
            self.0.add(seed)
        }

        fn delete(&self) -> Result<(), i32> {
            self.0.delete()
        }
    }

    fn sealed_under(vault: &Rc<Fake>, sealed: &Rc<Fake>, before: &Rc<Fake>) -> Sealed {
        Sealed {
            vault: Box::new(Shared(vault.clone())),
            sealed: Box::new(Shared(sealed.clone())),
            before: Box::new(Shared(before.clone())),
            question: None,
        }
    }

    fn sealed_asking(
        vault: &Rc<Fake>,
        sealed: &Rc<Fake>,
        before: &Rc<Fake>,
        question: &Prompt,
    ) -> Sealed {
        Sealed {
            question: Some(question.clone()),
            ..sealed_under(vault, sealed, before)
        }
    }

    #[test]
    fn a_question_reads_the_vault_key_once_for_every_network_and_kind_until_it_is_locked() {
        struct Network {
            key: ed25519::PrivateKey,
            classical: (Rc<Fake>, Rc<Fake>),
            moved: (Rc<Fake>, Rc<Fake>),
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let mldsa_file = dir.path().join("device-mldsa65.key");
        let vault = Rc::new(Fake::default());
        let fakes = || (Rc::new(Fake::default()), Rc::new(Fake::default()));
        let networks: Vec<Network> = (3u8..6)
            .map(|seed| Network {
                key: decode(&[seed; 32]).unwrap(),
                classical: fakes(),
                moved: fakes(),
            })
            .collect();
        let standing = Standing::none();
        let first = standing.question();
        for network in &networks {
            let (sealed, before) = &network.classical;
            let classical = sealed_asking(&vault, sealed, before, &first);
            assert!(add(&classical, &network.key).unwrap());
            let (sealed, before) = &network.moved;
            let moved = sealed_asking(&vault, sealed, before, &first);
            let made = open_seed_in(Some(&moved), None, &mldsa_file, KeyOpen::Made);
            assert!(made.unwrap().is_some());
        }
        let open_every_network = |question: &Prompt| {
            for network in &networks {
                let (sealed, before) = &network.classical;
                let classical = sealed_asking(&vault, sealed, before, question);
                let opened = open_in(Some(&classical), None, &file, false);
                assert_eq!(
                    opened.unwrap().unwrap().public_key(),
                    network.key.public_key()
                );
                let (sealed, before) = &network.moved;
                let moved = sealed_asking(&vault, sealed, before, question);
                let opened = open_seed_in(Some(&moved), None, &mldsa_file, KeyOpen::Held);
                assert!(opened.unwrap().is_some());
            }
        };
        let asked_by_the_first_question = vault.asked.get();
        open_every_network(&first);
        open_every_network(&standing.question());
        assert_eq!(
            vault.asked.get(),
            asked_by_the_first_question,
            "a network, a kind or a switch read the vault again under the run's question"
        );
        standing.end();
        open_every_network(&first);
        assert_eq!(
            vault.asked.get(),
            asked_by_the_first_question + 6,
            "a Lock left the vault key held by the question it ended"
        );
        let after_lock = standing.question();
        open_every_network(&after_lock);
        open_every_network(&after_lock);
        assert_eq!(
            vault.asked.get(),
            asked_by_the_first_question + 7,
            "the question after a Lock did not read the vault exactly once"
        );
        standing.end();
        vault.read.set(Some(CANCELLED));
        let (sealed, before) = &networks[0].classical;
        let refused = sealed_asking(&vault, sealed, before, &standing.question());
        assert!(open_in(Some(&refused), None, &file, false).is_err());
        open_every_network(&standing.question());
        open_every_network(&standing.question());
        assert_eq!(
            vault.asked.get(),
            asked_by_the_first_question + 9,
            "after a refusal the next open did not read the vault exactly once"
        );
        assert!(!file.exists());
        assert!(!mldsa_file.exists());
    }

    #[test]
    fn every_network_opens_on_the_one_touch_id_item() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let vault = Rc::new(Fake::default());
        let networks: Vec<_> = (3u8..6)
            .map(|seed| {
                let key = decode(&[seed; 32]).unwrap();
                (key, Rc::new(Fake::default()), Rc::new(Fake::default()))
            })
            .collect();
        for (key, sealed, before) in &networks {
            assert!(add(&sealed_under(&vault, sealed, before), key).unwrap());
            let kept = sealed.held().expect("the network's key was kept");
            let in_the_clear = kept
                .windows(32)
                .any(|window| window == key.encode().as_ref());
            assert!(!in_the_clear, "a network's key was kept in the clear");
        }
        let opened_from = |(key, sealed, before): &(ed25519::PrivateKey, Rc<Fake>, Rc<Fake>)| {
            let asked_before = before.asked.get();
            let kept = sealed_under(&vault, sealed, before);
            let opened = open_in(Some(&kept), None, &file, false).unwrap().unwrap();
            assert_eq!(opened.public_key(), key.public_key());
            before.asked.get() - asked_before
        };
        for network in &networks {
            assert_eq!(
                opened_from(network),
                0,
                "a network's key was read from a Touch ID item of its own"
            );
        }
        assert!(vault.held().is_some(), "the vault key was not kept");
        assert!(!file.exists());
    }

    #[test]
    fn a_key_behind_its_own_touch_id_item_is_sealed_once_and_that_item_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let key = decode(&[3u8; 32]).unwrap();
        let (vault, sealed) = (Rc::new(Fake::default()), Rc::new(Fake::default()));
        let before = Rc::new(Fake::holding(&key));
        let opened = open_in(
            Some(&sealed_under(&vault, &sealed, &before)),
            None,
            &file,
            false,
        );
        assert_eq!(opened.unwrap().unwrap().public_key(), key.public_key());
        assert!(
            before.held().is_none(),
            "the earlier build's item was left behind"
        );
        assert!(sealed.held().is_some(), "the moved key was not sealed");
        assert!(vault.held().is_some(), "no vault key sealed the moved key");
        let asked = before.asked.get();
        let again = open_in(
            Some(&sealed_under(&vault, &sealed, &before)),
            None,
            &file,
            false,
        );
        assert_eq!(again.unwrap().unwrap().public_key(), key.public_key());
        assert_eq!(
            before.asked.get(),
            asked,
            "a sealed key was looked for behind its own Touch ID again"
        );
        assert!(forget_in(Some(&sealed_under(&vault, &sealed, &before)), None).unwrap());
        assert!(
            sealed.held().is_none(),
            "a left network's key stayed sealed"
        );
        assert!(
            vault.held().is_some(),
            "leaving one network dropped every network's vault key"
        );
        assert!(!file.exists());
    }

    #[test]
    fn a_sealed_key_opens_only_under_its_vault_key_and_a_refusal_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let key = decode(&[3u8; 32]).unwrap();
        let (vault, sealed) = (Rc::new(Fake::default()), Rc::new(Fake::default()));
        let before = Rc::new(Fake::default());
        assert!(add(&sealed_under(&vault, &sealed, &before), &key).unwrap());
        let kept = sealed.held();
        vault.read.set(Some(CANCELLED));
        let open = |vault: &Rc<Fake>| {
            open_in(
                Some(&sealed_under(vault, &sealed, &before)),
                None,
                &file,
                false,
            )
        };
        let sentence = english(open(&vault).expect_err("a cancelled Touch ID opened the key"));
        assert!(sentence.contains("cancelled"), "{sentence}");
        let other_vault = Rc::new(Fake::default());
        other_vault.held.replace(Some(vec![9u8; 32]));
        assert!(
            open(&other_vault).is_err(),
            "a key opened under another vault key"
        );
        let no_vault = Rc::new(Fake::default());
        assert!(
            open(&no_vault).is_err(),
            "a sealed key with no vault key was taken for none"
        );
        assert!(
            no_vault.held().is_none(),
            "a vault key was made over a sealed key"
        );
        assert_eq!(sealed.held(), kept, "a refusal wrote over the sealed key");
        assert!(!file.exists());
    }

    #[test]
    fn an_mldsa_seed_is_minted_once_where_the_store_is_and_read_back_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device-mldsa65.key");
        let keychain = Fake::default();
        assert!(
            open_seed_in(Some(&keychain), None, &file, KeyOpen::Held)
                .unwrap()
                .is_none()
        );
        assert_eq!(keychain.held(), None, "a held open made a seed");
        let made = open_seed_in(Some(&keychain), None, &file, KeyOpen::Made)
            .unwrap()
            .unwrap();
        assert_eq!(keychain.held().as_deref(), Some(made.as_slice()));
        let held = open_seed_in(Some(&keychain), None, &file, KeyOpen::Held)
            .unwrap()
            .unwrap();
        assert_eq!(*held, *made);
        assert!(!file.exists());
        assert!(
            open_seed_in(None, None, &file, KeyOpen::Held)
                .unwrap()
                .is_none()
        );
        assert!(!file.exists(), "a held open wrote a file");
        let filed = open_seed_in(None, None, &file, KeyOpen::Made)
            .unwrap()
            .unwrap();
        let held = open_seed_in(None, None, &file, KeyOpen::Held)
            .unwrap()
            .unwrap();
        assert_eq!(*held, *filed);
        let refusing = Fake {
            read: std::cell::Cell::new(Some(AUTH_FAILED)),
            ..Fake::default()
        };
        assert!(open_seed_in(Some(&refusing), None, &file, KeyOpen::Made).is_err());
        assert_eq!(refusing.held(), None);
    }

    #[test]
    fn forgetting_a_key_deletes_it_from_both_stores_and_again_finds_none() {
        let key = decode(&[4u8; 32]).unwrap();
        let keychain = Fake::holding(&key);
        let entry = store(Some(&key), None);
        assert_eq!(forget_in(Some(&keychain), Some(&entry)), Ok(true));
        assert_eq!(keychain.held(), None);
        assert_eq!(held(&entry), None);
        assert_eq!(forget_in(Some(&keychain), Some(&entry)), Ok(false));
    }

    #[test]
    fn a_found_key_is_read_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let (account, other) = (decode(&[3u8; 32]).unwrap(), decode(&[4u8; 32]).unwrap());
        let keychain = Fake::holding(&account);
        let entry = store(Some(&other), None);
        let opened = open_in(Some(&keychain), Some(&entry), &file, false)
            .unwrap()
            .unwrap();
        assert_eq!(opened.public_key(), account.public_key());
        assert_eq!(keychain.held().as_deref(), Some(account.encode().as_ref()));
        assert_eq!(held(&entry).as_deref(), Some(other.encode().as_ref()));
        assert!(!file.exists());
    }

    #[test]
    fn a_file_keychain_key_moves_once_and_stays_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let account = decode(&[3u8; 32]).unwrap();
        let keychain = Fake::default();
        let entry = store(Some(&account), None);
        let moved = open_in(Some(&keychain), Some(&entry), &file, false)
            .unwrap()
            .unwrap();
        assert_eq!(moved.public_key(), account.public_key());
        assert_eq!(keychain.held().as_deref(), Some(account.encode().as_ref()));
        assert_eq!(held(&entry).as_deref(), Some(MOVED));
        let again = open_in(Some(&keychain), Some(&entry), &file, false)
            .unwrap()
            .unwrap();
        assert_eq!(again.public_key(), account.public_key());
    }

    #[test]
    fn a_failed_move_leaves_the_file_keychain_key_and_mints_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let account = decode(&[3u8; 32]).unwrap();
        let keychain = Fake {
            add: Some(LOCKED),
            ..Fake::default()
        };
        let entry = store(Some(&account), None);
        let sentence = english(open_in(Some(&keychain), Some(&entry), &file, false).unwrap_err());
        assert!(sentence.contains("safe where it was"), "{sentence}");
        assert!(sentence.contains("Unlock this Mac"), "{sentence}");
        assert_eq!(held(&entry).as_deref(), Some(account.encode().as_ref()));
        assert!(keychain.held().is_none());
        assert!(!file.exists());
    }

    #[test]
    fn a_build_without_the_entitlement_uses_the_file_keychain() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let (account, other) = (decode(&[3u8; 32]).unwrap(), decode(&[4u8; 32]).unwrap());
        let unentitled = || {
            [
                Fake {
                    read: Some(NOT_ENTITLED).into(),
                    add: Some(NOT_ENTITLED),
                    ..Fake::default()
                },
                Fake {
                    add: Some(NOT_ENTITLED),
                    ..Fake::default()
                },
            ]
        };
        for keychain in unentitled() {
            let entry = store(Some(&account), None);
            let opened = open_in(Some(&keychain), Some(&entry), &file, false)
                .unwrap()
                .unwrap();
            assert_eq!(opened.public_key(), account.public_key());
            assert_eq!(held(&entry).as_deref(), Some(account.encode().as_ref()));
            assert!(keychain.held().is_none());
            assert!(keychain.asked.get() > 0, "the keychain was never asked");
        }
        for keychain in unentitled() {
            let entry = store(None, None);
            let made = open_in(Some(&keychain), Some(&entry), &file, false)
                .unwrap()
                .unwrap();
            assert_eq!(held(&entry).as_deref(), Some(made.encode().as_ref()));
            assert!(keychain.held().is_none());
            let entry = store(None, None);
            let asked = keychain.asked.get();
            save_in(Some(&keychain), Some(&entry), &file, &other).unwrap();
            assert_eq!(held(&entry).as_deref(), Some(other.encode().as_ref()));
            assert!(
                asked > 0 && keychain.asked.get() > asked,
                "the keychain was never asked"
            );
        }
        assert!(!file.exists());
    }

    #[test]
    fn touch_id_refused_never_mints_and_never_writes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let account = decode(&[3u8; 32]).unwrap();
        let refusals = [
            (CANCELLED, "cancelled"),
            (AUTH_FAILED, "didn't match"),
            (LOCKED, "didn't let this app ask"),
        ];
        for (status, says) in refusals {
            let keychain = Fake {
                read: Some(status).into(),
                ..Fake::holding(&account)
            };
            let entry = store(None, None);
            let sentence =
                english(open_in(Some(&keychain), Some(&entry), &file, false).unwrap_err());
            assert!(sentence.contains(says), "{status}: {sentence}");
            assert_eq!(keychain.held().as_deref(), Some(account.encode().as_ref()));
            assert!(
                held(&entry).is_none(),
                "{status}: a key went to the file keychain"
            );
            assert!(!file.exists(), "{status}: a key went to the file");
        }
    }

    #[test]
    fn nothing_anywhere_mints_once_into_the_keychain() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let keychain = Fake::default();
        let entry = store(None, None);
        assert!(
            open_in(Some(&keychain), Some(&entry), &file, true)
                .unwrap()
                .is_none()
        );
        assert!(
            keychain.held().is_none(),
            "made one beside a password-locked key"
        );
        let made = open_in(Some(&keychain), Some(&entry), &file, false)
            .unwrap()
            .unwrap();
        assert_eq!(keychain.held().as_deref(), Some(made.encode().as_ref()));
        let again = open_in(Some(&keychain), Some(&entry), &file, false)
            .unwrap()
            .unwrap();
        assert_eq!(made.public_key(), again.public_key());
        let other = decode(&[4u8; 32]).unwrap();
        assert!(save_in(Some(&keychain), Some(&entry), &file, &other).is_err());
        assert_eq!(keychain.held().as_deref(), Some(made.encode().as_ref()));
        assert!(held(&entry).is_none());
        assert!(!file.exists());
    }

    #[test]
    fn a_move_that_races_reads_the_moved_key() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let account = decode(&[3u8; 32]).unwrap();
        let keychain = Fake {
            read: Some(NOT_FOUND).into(),
            ..Fake::holding(&account)
        };
        let entry = store(Some(&account), None);
        let opened = open_in(Some(&keychain), Some(&entry), &file, false)
            .unwrap()
            .unwrap();
        assert_eq!(opened.public_key(), account.public_key());
        assert_eq!(held(&entry).as_deref(), Some(account.encode().as_ref()));
        assert!(!file.exists());
    }

    #[test]
    fn a_moved_key_is_never_replaced_by_a_build_that_cannot_open_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let other = decode(&[4u8; 32]).unwrap();
        assert!(decode(MOVED).is_err());
        let unentitled = Fake {
            read: Some(NOT_ENTITLED).into(),
            add: Some(NOT_ENTITLED),
            ..Fake::default()
        };
        let entry = store(None, None);
        entry.set_secret(MOVED).unwrap();
        let sentence = english(open_in(Some(&unentitled), Some(&entry), &file, false).unwrap_err());
        assert!(sentence.contains("behind Touch ID"), "{sentence}");
        assert!(save_in(Some(&unentitled), Some(&entry), &file, &other).is_err());
        assert_eq!(held(&entry).as_deref(), Some(MOVED));
        assert!(unentitled.held().is_none());
        assert!(!file.exists());
    }

    #[test]
    fn key_storage_names_the_keychain_only_once_the_key_is_there() {
        let account = decode(&[3u8; 32]).unwrap();
        let level = |keychain: Fake| level_in(Some(&keychain));
        assert_eq!(level(Fake::holding(&account)), Ok(KeyLevel::Keychain));
        let locked = Fake {
            read: Some(LOCKED).into(),
            ..Fake::holding(&account)
        };
        assert_eq!(level(locked), Ok(KeyLevel::Keychain));
        assert_eq!(level(Fake::default()), Ok(KeyLevel::OsKeyring));
        let unentitled = Fake {
            read: Some(NOT_ENTITLED).into(),
            ..Fake::default()
        };
        assert_eq!(level(unentitled), Ok(KeyLevel::OsKeyring));
        assert_eq!(level_in(None), Ok(KeyLevel::OsKeyring));
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "writes this Mac's login keychain"]
    fn an_unentitled_build_keeps_its_key_in_the_file_keychain() {
        let service = "ducktape-device-key-probe";
        let account = format!("probe:{}", rand::random::<u64>());
        let item = keychain::Item::new(
            service,
            account.clone(),
            keychain::Access::TouchId(Some(Prompt::new())),
        );
        assert_eq!(item.copy().map(drop), Err(NOT_ENTITLED));
        assert_eq!(item.find(), Err(NOT_ENTITLED));
        os_store().unwrap();
        let entry = keyring::Entry::new(service, &account).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let made = open_in(Some(&item), Some(&entry), &file, false);
        let again = open_in(Some(&item), Some(&entry), &file, false);
        let in_file_keychain = kept(&entry);
        entry.delete_credential().unwrap();
        let made = made.unwrap().unwrap();
        assert_eq!(again.unwrap().unwrap().public_key(), made.public_key());
        assert_eq!(
            in_file_keychain.unwrap().as_deref().map(Vec::as_slice),
            Some(made.encode().as_ref())
        );
        assert!(!file.exists());
    }

    #[test]
    fn an_old_recovery_phrase_is_the_same_key() {
        let seed = [9u8; 32];
        let words = keystore::userkey::mnemonic_of_seed(&seed);
        let from_words = decode(&keystore::userkey::seed_of_mnemonic(&words).unwrap()).unwrap();
        assert_eq!(decode(&seed).unwrap().public_key(), from_words.public_key());
        assert_eq!(
            from_words.encode().as_ref(),
            seed.as_slice(),
            "a key encodes as its seed"
        );
    }
}
