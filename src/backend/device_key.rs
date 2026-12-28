//! This device's key for a network, an ML-DSA-65 key made the first time the device meets it and
//! kept by core's `keystore::device`: in the OS key store, or in a file with
//! `DUCKTAPE_DEVICE_KEY_STORE=file`. An Ed25519 key an earlier build made is opened and never made.
//! No password, no recovery phrase: a lost device's key is not recovered, the ACCOUNT is (another
//! device, a passkey or a recovery key adds the new device's key). keystore says what stopped a
//! key ([`Refusal`]); [`words`] says it to the person.
//!
//! What this file adds is the Mac's store in front of that one: the data protection keychain, this
//! device only, never synchronized. One item there is behind Touch ID (the login password on a Mac
//! without it): the vault key, which every network's key is sealed under ([`Sealed`]), so the keys
//! themselves are locked, not a check in front of them. That item is the only read that asks: a
//! run's first read of it asks, every later read rides that answer ([`Prompt`]), and only a refusal
//! or Lock makes the next read ask again, however many networks the device holds. A key an earlier
//! build kept behind Touch ID on its own is sealed once and its item deleted, as a window first shows
//! its network: that item asks for itself, and a read for a network no window shows ([`Asks::Nobody`])
//! leaves it.

use std::sync::Arc;

use ducktape_host::backend::Asks;
use ducktape_host::contract::{KeyKind, KeyLevel, NetworkKeys};
use ducktape_host::locale::{Phrase, phrase};
use keystore::Kind;
use keystore::device::{Added, Front, Secret};
use keystore::kind::Seed;
use zeroize::Zeroizing;

pub(crate) const SERVICE: &str = "dev.ducktape.app";

/// The keyring of no network, whose names hold no space.
pub(crate) const NO_NETWORK: &str = "no network";

type Place = keystore::device::Place<i32>;
type Refusal = keystore::device::Refusal<i32>;
type Shut = keystore::device::Shut<i32>;

const NOT_FOUND: i32 = -25300;
const DUPLICATE: i32 = -25299;
const NOT_ENTITLED: i32 = -34018;
const CANCELLED: i32 = -128;
const AUTH_FAILED: i32 = -25293;
const LOCKED: i32 = -25308;

pub(crate) fn file_only() -> bool {
    cfg!(test) || keystore::device::file_only()
}

pub(crate) fn refused(error: keyring::Error) -> Phrase {
    words(keystore::device::refused(error))
}

trait Keychain {
    fn copy(&self) -> Result<Zeroizing<Vec<u8>>, i32>;
    fn find(&self) -> Result<(), i32>;
    fn add(&self, seed: &[u8]) -> Result<(), i32>;
    fn delete(&self) -> Result<(), i32>;
}

/// The data protection keychain as the store in front of the OS key store.
struct Behind(Box<dyn Keychain>);

impl Front for Behind {
    type Refusal = i32;

    fn copy(&self) -> Result<Option<Secret>, Shut> {
        match self.0.copy() {
            Ok(seed) => Ok(Some(seed)),
            Err(NOT_FOUND) => Ok(None),
            Err(status) => Err(shut(status)),
        }
    }

    fn add(&self, seed: &[u8]) -> Result<Added, Shut> {
        match self.0.add(seed) {
            Ok(()) => Ok(Added::Kept),
            Err(DUPLICATE) => Ok(Added::Occupied),
            Err(status) => Err(shut(status)),
        }
    }

    fn delete(&self) -> Result<bool, Shut> {
        match self.0.delete() {
            Ok(()) => Ok(true),
            Err(NOT_FOUND) => Ok(false),
            Err(status) => Err(shut(status)),
        }
    }
}

fn shut(status: i32) -> Shut {
    match status {
        NOT_ENTITLED => Shut::NotEntitled,
        status => Shut::Refused(status),
    }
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
            let vault_key = Zeroizing::new(keystore::kind::new_seed().to_vec());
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

fn kept_as(kind: KeyKind) -> Kind {
    match kind {
        KeyKind::Ed25519 => Kind::Ed25519,
        KeyKind::MlDsa65 => Kind::MlDsa65,
    }
}

fn account(keyring: &str, kind: Kind) -> Result<String, Phrase> {
    let name = match kind {
        Kind::Ed25519 => "device-key",
        Kind::MlDsa65 => "device-key-mldsa65",
    };
    let home = ducktape_home::root().map_err(super::no_home)?;
    Ok(format!("{name}:{}:{keyring}", home.display()))
}

#[cfg(target_os = "macos")]
fn front(
    account: &str,
    prompt: Option<&Prompt>,
    asks: Asks,
) -> Result<Option<Box<dyn Keychain>>, Phrase> {
    let home = ducktape_home::root().map_err(super::no_home)?;
    let asked = |question: Option<Prompt>| {
        keychain::Access::TouchId(question.filter(|_| asks == Asks::Person))
    };
    Ok(Some(Box::new(Sealed {
        vault: Box::new(keychain::Item::new(
            SERVICE,
            format!("device-key-vault:{}", home.display()),
            asked(prompt.cloned()),
        )),
        sealed: Box::new(keychain::Item::new(
            SERVICE,
            format!("sealed-{account}"),
            keychain::Access::WhenUnlocked,
        )),
        before: Box::new(keychain::Item::new(
            SERVICE,
            account.to_owned(),
            asked(Some(Prompt::new())),
        )),
        question: prompt.cloned(),
    })))
}

#[cfg(not(target_os = "macos"))]
fn front(_: &str, _: Option<&Prompt>, _: Asks) -> Result<Option<Box<dyn Keychain>>, Phrase> {
    Ok(None)
}

fn place(keyring: &str, kind: Kind, prompt: Option<&Prompt>, asks: Asks) -> Result<Place, Phrase> {
    #[cfg(test)]
    tests::opened_on(keyring, prompt);
    let name = match kind {
        Kind::Ed25519 => "device.key",
        Kind::MlDsa65 => "device-mldsa65.key",
    };
    let file = super::keystore_root(keyring)?.join(name);
    if file_only() {
        return Ok(Place::in_file(kind, file));
    }
    let account = account(keyring, kind)?;
    let place = Place::in_os(SERVICE, kind, &account, file).map_err(words)?;
    Ok(match front(&account, prompt, asks)? {
        Some(keychain) => place.behind(Box::new(Behind(keychain))),
        None => place,
    })
}

fn signer(key: impl noded_client::Signer + 'static) -> Arc<dyn noded_client::Signer> {
    Arc::new(key)
}

fn kept(
    keyring: &str,
    classical: Option<Arc<dyn noded_client::Signer>>,
    moved: Option<Arc<dyn noded_client::Signer>>,
) -> NetworkKeys {
    NetworkKeys {
        password_locked: classical.is_none() && super::key_exists(keyring),
        classical,
        moved,
    }
}

pub(crate) fn open_all(keyring: &str, prompt: &Prompt) -> Result<NetworkKeys, Phrase> {
    let open = |kind| {
        let place = place(keyring, kind, Some(prompt), Asks::Person)?;
        place.open().map(|key| key.map(signer)).map_err(words)
    };
    Ok(kept(keyring, open(Kind::Ed25519)?, open(Kind::MlDsa65)?))
}

/// `open_all` riding `prompt`'s answer alone: none where a key is still behind a question of its own.
pub(crate) fn open_unasked(keyring: &str, prompt: &Prompt) -> Result<Option<NetworkKeys>, Phrase> {
    let open = |kind| {
        let place = place(keyring, kind, Some(prompt), Asks::Nobody)?;
        unasked(place.open().map(|key| key.map(signer)))
    };
    let (classical, moved) = (open(Kind::Ed25519)?, open(Kind::MlDsa65)?);
    let keys = classical.zip(moved);
    Ok(keys.map(|(classical, moved)| kept(keyring, classical, moved)))
}

fn unasked<T>(opened: Result<T, Refusal>) -> Result<Option<T>, Phrase> {
    match opened {
        Err(Refusal::Front(LOCKED)) => Ok(None),
        opened => opened.map(Some).map_err(words),
    }
}

pub(crate) fn make(
    keyring: &str,
    prompt: &Prompt,
) -> Result<Arc<dyn noded_client::Signer>, Phrase> {
    let made = place(keyring, Kind::MlDsa65, Some(prompt), Asks::Person)?.make();
    made.map(signer).map_err(words)
}

/// Whether the key store keeps a key made under `keyring`, which no network's is: one is made there
/// and taken away again, since a store that is locked, absent or has no keyring yet says so of a write.
pub(crate) fn would_keep(keyring: &str, prompt: &Prompt) -> Result<(), Phrase> {
    if file_only() {
        return Ok(());
    }
    make(keyring, prompt)?;
    forget(keyring).map(drop)
}

pub(crate) fn save(keyring: &str, kind: Kind, seed: Seed) -> Result<(), Phrase> {
    let place = place(keyring, kind, Some(&Prompt::standing()), Asks::Person)?;
    place.keep(seed).map_err(words)
}

pub(crate) fn forget(keyring: &str) -> Result<bool, Phrase> {
    let mut held = false;
    for kind in Kind::ALL {
        let place = place(keyring, kind, None, Asks::Nobody)?;
        held |= place.forget().map_err(words)?;
    }
    Ok(held)
}

pub(crate) fn level(keyring: &str, kind: KeyKind) -> Result<KeyLevel, Phrase> {
    if file_only() {
        return Ok(KeyLevel::File);
    }
    let account = account(keyring, kept_as(kind))?;
    keystore::device::entry(SERVICE, &account).map_err(refused)?;
    level_in(front(&account, None, Asks::Nobody)?.as_deref())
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

fn words(refusal: Refusal) -> Phrase {
    let (no_keyring, no_keyring_ko) = match cfg!(target_os = "linux") {
        true => (
            " If this device has no keyring, start the app with DUCKTAPE_DEVICE_KEY_STORE=file to keep its key in a file.",
            " 이 기기에 키링이 없으면 DUCKTAPE_DEVICE_KEY_STORE=file로 앱을 시작해 키를 파일에 보관하세요.",
        ),
        false => ("", ""),
    };
    match refusal {
        Refusal::Front(status) => keychain_refused(status),
        Refusal::Locked => phrase(
            format!(
                "The system's key store is locked or has no keyring yet. Unlock it or make one, then try again.{no_keyring}"
            ),
            format!(
                "시스템 키 저장소가 잠겨 있거나 아직 키링이 없습니다. 잠금을 풀거나 키링을 만든 뒤 다시 시도하세요.{no_keyring_ko}"
            ),
        ),
        Refusal::Several => phrase(
            format!(
                "The system's key store holds more than one {SERVICE} key for this network, so none is used. Remove the one this device doesn't use, then try again."
            ),
            format!(
                "시스템 키 저장소에 이 네트워크의 {SERVICE} 키가 둘 이상 있어 어느 것도 쓰지 않았습니다. 이 기기가 쓰지 않는 키를 지운 뒤 다시 시도하세요."
            ),
        ),
        Refusal::Unanswered => phrase(
            format!(
                "The system's key store said no or didn't answer. If it asks, allow this app, then try again.{no_keyring}"
            ),
            format!(
                "시스템 키 저장소가 거부했거나 응답하지 않았습니다. 물어보면 이 앱을 허용한 뒤 다시 시도하세요.{no_keyring_ko}"
            ),
        ),
        Refusal::Elsewhere => phrase(
            "This device's key is kept behind Touch ID by the installed Ducktape; this build can't open it.",
            "이 기기의 키는 설치된 Ducktape가 Touch ID 뒤에 보관하고 있어, 이 빌드에서는 열 수 없습니다.",
        ),
        Refusal::Damaged => phrase(
            "This device's key is damaged.",
            "이 기기의 키가 손상되었습니다.",
        ),
        Refusal::Another => phrase(
            "This device already keeps another key for this network.",
            "이 기기에는 이 네트워크의 다른 키가 이미 있습니다.",
        ),
        Refusal::NotMoved(status) => not_moved(status),
        Refusal::NotMarked => phrase(
            "This device's key moved behind Touch ID, but its old copy in the login keychain couldn't be marked as moved, so the key is safe in both places. Try again to open it.",
            "이 기기의 키를 Touch ID 뒤로 옮겼지만, 로그인 키체인에 있던 사본에 옮겼다는 표시를 하지 못했습니다. 키는 두 곳에 안전하게 있습니다. 다시 시도해 여세요.",
        ),
        Refusal::TakenAway => phrase(
            "This device's key was taken away while it was being kept. Try again.",
            "이 기기의 키를 보관하는 사이에 키가 사라졌습니다. 다시 시도하세요.",
        ),
        Refusal::Unread(error) => phrase(
            format!("This device's key could not be read: {error}"),
            format!("이 기기의 키를 읽지 못했습니다: {error}"),
        ),
        Refusal::Unkept(error) => phrase(
            format!("This device's key could not be kept: {error}"),
            format!("이 기기의 키를 보관하지 못했습니다: {error}"),
        ),
        Refusal::NotForgotten(error) => phrase(
            format!("This device's key could not be removed: {error}"),
            format!("이 기기의 키를 지우지 못했습니다: {error}"),
        ),
    }
}

fn not_moved(status: i32) -> Phrase {
    tracing::info!(target: "ducktape::keys", status, "data protection keychain refused the move");
    let (unlock, unlock_ko) = match status {
        LOCKED => (" Unlock this Mac first.", " 먼저 이 Mac의 잠금을 푸세요."),
        _ => ("", ""),
    };
    phrase(
        format!(
            "This device's key couldn't move behind Touch ID, so it stays safe where it was; the move is tried again next time.{unlock}"
        ),
        format!(
            "이 기기의 키를 Touch ID 뒤로 옮기지 못해 원래 자리에 안전하게 두었습니다. 다음에 다시 옮겨 봅니다.{unlock_ko}"
        ),
    )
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

    const RELEASE_SIGNING_TEAM: &str = publisher::APPLE_TEAM;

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

    /// Who an item asks before it is read: the person, by Touch ID, on the question given, and with
    /// none it is refused as `LOCKED`; or no one while this Mac is unlocked.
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
            // SAFETY: the Security framework's constant key
            self.unasked(unsafe { kSecReturnAttributes })
        }

        fn unasked(&self, returned: CFStringRef) -> Result<CFType, i32> {
            // SAFETY: the Security framework's constant key and value
            self.matching(unsafe {
                [
                    (returned, CFBoolean::true_value().into_CFType()),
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
                Access::TouchId(Some(prompt)) => self.asked(prompt)?,
                // SAFETY: the Security framework's constant key
                Access::TouchId(None) => self.unasked(unsafe { kSecReturnData })?,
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
    use std::path::Path;
    use std::rc::Rc;

    use ducktape_host::locale::Tongue;

    #[test]
    fn the_release_signature_grants_the_keychain_group_the_device_key_is_kept_in() {
        let signing = include_str!("../../ops/sign-app-macos.sh");
        assert!(signing.contains(&format!("\ndevice_key_group={SERVICE}\n")));
        let app = r#"entitle "$app" "$profile" app "$entitlements" "$device_key_group""#;
        assert!(signing.contains(app));
        let granted = signing.matches("\"$device_key_group\"").count();
        assert_eq!(granted, 1, "the widgets can take the device key");
    }

    static OPENED: std::sync::Mutex<Vec<(String, std::thread::ThreadId, usize)>> =
        std::sync::Mutex::new(Vec::new());

    pub(super) fn opened_on(keyring: &str, prompt: Option<&Prompt>) {
        let Some(prompt) = prompt else {
            return;
        };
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
        let mut open = os.make_device_key(keyring);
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
        assert!(opened.is_ok(), "no key opened in its turn");
        assert!(read(), "the store was never read");
    }

    #[test]
    fn the_desktop_opens_its_key_off_the_thread_that_awaits_it() {
        use ducktape_host::contract::OsServices as _;
        let keyring = "opened-off-the-awaiting-thread";
        let os = crate::os::DesktopOs::new().unwrap();
        let caller = std::thread::current().id();
        let opened = rt::task::handle().block_on(os.make_device_key(keyring));
        assert!(opened.is_ok(), "no key opened");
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

    #[derive(Default)]
    struct Fake {
        held: std::cell::RefCell<Option<Vec<u8>>>,
        read: std::cell::Cell<Option<i32>>,
        asked: std::cell::Cell<u32>,
    }

    impl Fake {
        fn holding(seed: &Seed) -> Self {
            let fake = Self::default();
            fake.held.replace(Some(seed.to_vec()));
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
            match self.held() {
                Some(_) => Err(DUPLICATE),
                None => {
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

    fn seed(byte: u8) -> Seed {
        Zeroizing::new([byte; 32])
    }

    fn public(kind: Kind, seed: &Seed) -> Vec<u8> {
        kind.signer(seed).public_key()
    }

    fn behind(keychain: Sealed, kind: Kind, file: &Path) -> Place {
        Place::in_file(kind, file.to_owned()).behind(Box::new(Behind(Box::new(keychain))))
    }

    #[test]
    fn a_question_reads_the_vault_key_once_for_every_network_and_kind_until_it_is_locked() {
        struct Network {
            seed: Seed,
            classical: (Rc<Fake>, Rc<Fake>),
            moved: (Rc<Fake>, Rc<Fake>),
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let vault = Rc::new(Fake::default());
        let fakes = || (Rc::new(Fake::default()), Rc::new(Fake::default()));
        let networks: Vec<Network> = (3u8..6)
            .map(|byte| Network {
                seed: seed(byte),
                classical: fakes(),
                moved: fakes(),
            })
            .collect();
        let place = |(sealed, before): &(Rc<Fake>, Rc<Fake>), kind, question: &Prompt| {
            behind(sealed_asking(&vault, sealed, before, question), kind, &file)
        };
        let standing = Standing::none();
        let first = standing.question();
        for network in &networks {
            place(&network.classical, Kind::Ed25519, &first)
                .keep(network.seed.clone())
                .unwrap();
            place(&network.moved, Kind::MlDsa65, &first).make().unwrap();
        }
        let open_every_network = |question: &Prompt| {
            for network in &networks {
                let opened = place(&network.classical, Kind::Ed25519, question).open();
                assert_eq!(
                    opened.unwrap().unwrap().public_key(),
                    public(Kind::Ed25519, &network.seed)
                );
                let opened = place(&network.moved, Kind::MlDsa65, question).open();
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
        let refused = place(&networks[0].classical, Kind::Ed25519, &standing.question());
        assert!(refused.open().is_err());
        open_every_network(&standing.question());
        open_every_network(&standing.question());
        assert_eq!(
            vault.asked.get(),
            asked_by_the_first_question + 9,
            "after a refusal the next open did not read the vault exactly once"
        );
        assert!(!file.exists());
    }

    #[test]
    fn every_network_opens_on_the_one_touch_id_item() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let vault = Rc::new(Fake::default());
        for byte in 3u8..6 {
            let (sealed, before) = (Rc::new(Fake::default()), Rc::new(Fake::default()));
            let place = || {
                let sealed = sealed_under(&vault, &sealed, &before);
                behind(sealed, Kind::Ed25519, &file)
            };
            place().keep(seed(byte)).unwrap();
            let kept = sealed.held().expect("the network's key was kept");
            let in_the_clear = kept.windows(32).any(|window| window == *seed(byte));
            assert!(!in_the_clear, "a network's key was kept in the clear");
            let asked_before = before.asked.get();
            assert_eq!(
                place().open().unwrap().unwrap().public_key(),
                public(Kind::Ed25519, &seed(byte))
            );
            assert_eq!(
                before.asked.get(),
                asked_before,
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
        let (vault, sealed) = (Rc::new(Fake::default()), Rc::new(Fake::default()));
        let before = Rc::new(Fake::holding(&seed(3)));
        let place = || {
            let sealed = sealed_under(&vault, &sealed, &before);
            behind(sealed, Kind::Ed25519, &file)
        };
        let opened = || place().open().unwrap().unwrap().public_key();
        assert_eq!(opened(), public(Kind::Ed25519, &seed(3)));
        assert!(
            before.held().is_none(),
            "the earlier build's item was left behind"
        );
        assert!(sealed.held().is_some(), "the moved key was not sealed");
        assert!(vault.held().is_some(), "no vault key sealed the moved key");
        let asked = before.asked.get();
        assert_eq!(opened(), public(Kind::Ed25519, &seed(3)));
        assert_eq!(
            before.asked.get(),
            asked,
            "a sealed key was looked for behind its own Touch ID again"
        );
        assert!(place().forget().unwrap());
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
    fn a_read_that_asks_nobody_rides_the_answer_and_leaves_a_key_that_asks_itself() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let [vault, sealed, own, none] = std::array::from_fn(|_| Rc::new(Fake::default()));
        let question = Prompt::new();
        let opened = |sealed: &Rc<Fake>, before: &Rc<Fake>, question: &Prompt| {
            let keychain = sealed_asking(&vault, sealed, before, question);
            let opened = behind(keychain, Kind::Ed25519, &file).open();
            unasked(opened).map(|key| key.map(|key| key.map(|key| key.public_key())))
        };
        let shown = sealed_asking(&vault, &sealed, &none, &question);
        behind(shown, Kind::Ed25519, &file).keep(seed(3)).unwrap();
        vault.read.set(Some(LOCKED));
        let key = public(Kind::Ed25519, &seed(3));
        assert_eq!(opened(&sealed, &none, &question), Ok(Some(Some(key))));
        assert_eq!(
            opened(&sealed, &none, &Prompt::new()),
            Ok(None),
            "a vault key nobody answered for was taken for a refusal"
        );
        own.held.replace(Some(seed(4).to_vec()));
        own.read.set(Some(LOCKED));
        assert_eq!(opened(&none, &own, &question), Ok(None));
        assert!(own.held().is_some(), "a key nobody asked for left its item");
    }

    #[test]
    fn a_sealed_key_opens_only_under_its_vault_key_and_a_refusal_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("device.key");
        let (vault, sealed) = (Rc::new(Fake::default()), Rc::new(Fake::default()));
        let before = Rc::new(Fake::default());
        let place = |vault: &Rc<Fake>| {
            let sealed = sealed_under(vault, &sealed, &before);
            behind(sealed, Kind::Ed25519, &file)
        };
        let refused = |vault: &Rc<Fake>, why: &str| place(vault).open().map(drop).expect_err(why);
        place(&vault).keep(seed(3)).unwrap();
        let kept = sealed.held();
        vault.read.set(Some(CANCELLED));
        let cancelled = refused(&vault, "a cancelled Touch ID opened the key");
        assert!(
            matches!(cancelled, Refusal::Front(CANCELLED)),
            "{cancelled:?}"
        );
        let other_vault = Rc::new(Fake::holding(&seed(9)));
        refused(&other_vault, "a key opened under another vault key");
        let no_vault = Rc::new(Fake::default());
        refused(
            &no_vault,
            "a sealed key with no vault key was taken for none",
        );
        assert!(
            no_vault.held().is_none(),
            "a vault key was made over a sealed key"
        );
        assert_eq!(sealed.held(), kept, "a refusal wrote over the sealed key");
        assert!(!file.exists());
    }

    #[test]
    fn a_keychain_status_is_nothing_kept_no_entitlement_or_a_refusal() {
        let read = |status| {
            let keychain = Fake {
                read: Some(status).into(),
                ..Fake::holding(&seed(3))
            };
            Behind(Box::new(keychain)).copy()
        };
        assert_eq!(read(NOT_FOUND), Ok(None));
        assert_eq!(read(NOT_ENTITLED), Err(Shut::NotEntitled));
        for status in [CANCELLED, AUTH_FAILED, LOCKED, UNREADABLE] {
            assert_eq!(read(status), Err(Shut::Refused(status)));
        }
        let keychain = Behind(Box::new(Fake::default()));
        assert_eq!(keychain.delete(), Ok(false));
        assert_eq!(keychain.add(&*seed(3)), Ok(Added::Kept));
        assert_eq!(keychain.add(&*seed(4)), Ok(Added::Occupied));
        assert_eq!(keychain.delete(), Ok(true));
    }

    #[test]
    fn every_refusal_is_said_in_both_languages() {
        let failed = || std::io::Error::other("disk full");
        let refusals = [
            (Refusal::Front(CANCELLED), "cancelled", "취소했습니다"),
            (Refusal::Front(AUTH_FAILED), "didn't match", "맞지 않아"),
            (
                Refusal::Front(LOCKED),
                "didn't let this app ask",
                "묻지 못하게",
            ),
            (Refusal::Front(UNREADABLE), "said no", "거부했거나"),
            (Refusal::Locked, "is locked", "잠겨 있거나"),
            (Refusal::Several, "more than one", "둘 이상"),
            (Refusal::Unanswered, "allow this app", "이 앱을 허용"),
            (Refusal::Elsewhere, "this build can't", "이 빌드에서는"),
            (Refusal::Damaged, "damaged", "손상"),
            (Refusal::Another, "another key", "다른 키"),
            (Refusal::NotMoved(CANCELLED), "stays safe", "안전하게"),
            (
                Refusal::NotMoved(LOCKED),
                "Unlock this Mac",
                "Mac의 잠금을 푸세요",
            ),
            (Refusal::NotMarked, "both places", "두 곳에"),
            (Refusal::TakenAway, "taken away", "사라졌습니다"),
            (Refusal::Unread(failed()), "read: disk full", "disk full"),
            (Refusal::Unkept(failed()), "kept: disk full", "disk full"),
            (
                Refusal::NotForgotten(failed()),
                "removed: disk full",
                "disk full",
            ),
        ];
        for (refusal, english, korean) in refusals {
            let which = format!("{refusal:?}");
            let said = words(refusal);
            let (in_english, in_korean) = (said.of(Tongue::English), said.of(Tongue::Korean));
            assert!(in_english.contains(english), "{which}: {in_english}");
            assert!(in_korean.contains(korean), "{which}: {in_korean}");
            assert_ne!(in_english, in_korean, "{which}");
        }
    }

    #[test]
    fn key_storage_names_the_keychain_only_once_the_key_is_there() {
        let level = |keychain: Fake| level_in(Some(&keychain));
        assert_eq!(level(Fake::holding(&seed(3))), Ok(KeyLevel::Keychain));
        let locked = Fake {
            read: Some(LOCKED).into(),
            ..Fake::holding(&seed(3))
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
}
