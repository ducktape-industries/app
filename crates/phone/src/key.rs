//! This device's key, held by the OS key store the Expo build used: the
//! Secure Enclave and the Keychain through `DeviceKeyStore.swift` over the C
//! ABI ([`ios`]), Android Keystore through `DeviceKeyStore.kt` over JNI
//! ([`android`]). Rust asks the store for a public key or a signature; the
//! key never leaves the store's side.
//!
//! Ported from the Expo core (mobile `crates/mobile-core/src/key.rs` and
//! `key/{ios,android}.rs`, mobile dev 6f23151): the same aliases, so the
//! update from the Expo build to this one finds the same key (wasm-mobile
//! SPEC §4.8).

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "android")]
use android as store;
#[cfg(target_os = "ios")]
use ios as store;

use ducktape_host::contract::KeyLevel;
#[cfg(any(target_os = "ios", target_os = "android"))]
use ducktape_host::contract::KeyStorage;
use ducktape_host::locale::{Phrase, phrase};

/// What went wrong asking the key store, as a sentence.
pub type KeyResult<T> = Result<T, Phrase>;

/// The store's alias of this device's key for `keyring` (the directory
/// `noded_client::keyring::bind` names): the Expo build's
/// `ducktape:device-key:<keyring>` (mobile `key.rs:41-42`), letter for
/// letter, or the update loses the key.
pub fn alias(keyring: &str) -> String {
    format!("ducktape:device-key:{keyring}")
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn moved_alias(keyring: &str) -> String {
    format!("ducktape:device-key-mldsa65:{keyring}")
}

/// The Ed25519 key an earlier build kept for one keyring: the store's alias
/// and its public half, read once.
#[cfg(any(target_os = "ios", target_os = "android"))]
pub struct DeviceKey {
    alias: String,
    public: [u8; 32],
}

#[cfg(any(target_os = "ios", target_os = "android"))]
impl DeviceKey {
    /// The key for `keyring`; the store refuses where it keeps none.
    pub fn open(keyring: &str) -> KeyResult<Self> {
        let alias = alias(keyring);
        Ok(Self {
            public: store::public_key(&alias)?,
            alias,
        })
    }
}

#[cfg(any(target_os = "ios", target_os = "android"))]
impl noded_client::Signer for DeviceKey {
    fn scheme(&self) -> abi::Scheme {
        abi::Scheme::Ed25519
    }

    fn public_key(&self) -> Vec<u8> {
        self.public.to_vec()
    }

    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, Result<Vec<u8>, noded_client::SignError>> {
        let alias = self.alias.clone();
        let message = commonware_utils::union_unique(namespace, message);
        Box::pin(async move {
            rt::task::blocking(move || store::sign(&alias, &message))
                .await
                .map_err(|_| unfinished())?
                .map(|signature| signature.to_vec())
                .map_err(noded_client::SignError)
        })
    }
}

/// This device's ML-DSA-65 key for one keyring: a seed the store makes on
/// first ask and seals, opened into memory only to sign.
#[cfg(any(target_os = "ios", target_os = "android"))]
pub struct MovedKey {
    alias: String,
    public: Vec<u8>,
}

#[cfg(any(target_os = "ios", target_os = "android"))]
impl MovedKey {
    pub fn open(keyring: &str) -> KeyResult<Self> {
        let alias = moved_alias(keyring);
        let seed = store::seed(&alias)?;
        Ok(Self {
            public: mldsa::SigningKey::from_seed(&seed).public_key(),
            alias,
        })
    }
}

#[cfg(any(target_os = "ios", target_os = "android"))]
impl noded_client::Signer for MovedKey {
    fn scheme(&self) -> abi::Scheme {
        abi::Scheme::MlDsa65
    }

    fn public_key(&self) -> Vec<u8> {
        self.public.clone()
    }

    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, Result<Vec<u8>, noded_client::SignError>> {
        let alias = self.alias.clone();
        let (namespace, message) = (namespace.to_vec(), message.to_vec());
        Box::pin(async move {
            rt::task::blocking(move || {
                let seed = store::seed(&alias)?;
                Ok(mldsa::SigningKey::from_seed(&seed).sign(&namespace, &message))
            })
            .await
            .map_err(|_| unfinished())?
            .map_err(noded_client::SignError)
        })
    }
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn alias_of(keyring: &str, kind: ducktape_host::contract::KeyKind) -> String {
    match kind {
        ducktape_host::contract::KeyKind::Ed25519 => alias(keyring),
        ducktape_host::contract::KeyKind::MlDsa65 => moved_alias(keyring),
    }
}

#[cfg(any(target_os = "ios", target_os = "android"))]
pub(crate) fn held(keyring: &str, kind: ducktape_host::contract::KeyKind) -> KeyResult<bool> {
    store::exists(&alias_of(keyring, kind))
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn unfinished() -> noded_client::SignError {
    noded_client::SignError(phrase(
        "the key store's work did not finish",
        "키 저장소가 작업을 마치지 못했습니다.",
    ))
}

/// Where the key for `keyring` is kept, in the store's words.
#[cfg(any(target_os = "ios", target_os = "android"))]
pub fn storage(keyring: &str, kind: ducktape_host::contract::KeyKind) -> KeyResult<KeyStorage> {
    let alias = alias_of(keyring, kind);
    let (sealed, level) = store::storage(&alias)?;
    Ok(KeyStorage {
        sealed,
        level: level_of(&level)?,
    })
}

/// What a Java exception from the key store says to a person: its message,
/// or, where it carries none (AndroidKeyStore's `AEADBadTagException`), its
/// class.
pub fn java_refusal(class: &str, message: &str) -> Phrase {
    let unsaid = message.is_empty() || message == "<NULL>";
    match unsaid {
        true => {
            let short = class.rsplit(['.', '/']).next().unwrap_or(class);
            phrase(
                format!("The key store refused ({short})."),
                format!("키 저장소가 거부했습니다({short})."),
            )
        }
        false => refused(message),
    }
}

/// The app's own sentence over what the key store said.
pub fn refused(said: &str) -> Phrase {
    phrase(
        format!("The key store refused: {said}"),
        format!("키 저장소가 거부했습니다: {said}"),
    )
}

/// A store's level word as the host names it. The Swift store answers
/// `secure-enclave` or `keychain`; the Kotlin one `strongbox`, `tee`,
/// `secure` (secure hardware, which one not said), `software` or `unknown`.
/// The last two kinds of answer have no level of their own in the contract
/// and are said as they are rather than guessed.
pub fn level_of(word: &str) -> KeyResult<KeyLevel> {
    match word {
        "secure-enclave" => Ok(KeyLevel::SecureEnclave),
        "keychain" => Ok(KeyLevel::Keychain),
        "strongbox" => Ok(KeyLevel::KeystoreStrongBox),
        "tee" => Ok(KeyLevel::KeystoreTee),
        "software" => Ok(KeyLevel::KeystoreSoftware),
        other => Err(phrase(
            format!(
                "The key store names where this key is kept as `{other}`, which this app does not read yet."
            ),
            format!(
                "키 저장소가 이 키의 보관 위치를 `{other}`로 알렸는데, 이 앱은 아직 그 값을 읽지 못합니다."
            ),
        )),
    }
}

/// A view's secrets (`contract::Secrets`) in the store that keeps this
/// device's key: the Keychain on iOS, a file sealed by a Keystore key on
/// Android.
#[cfg(any(target_os = "ios", target_os = "android"))]
pub struct PhoneSecrets;

#[cfg(any(target_os = "ios", target_os = "android"))]
impl ducktape_host::contract::Secrets for PhoneSecrets {
    fn get(
        &self,
        name: &str,
    ) -> rt::Fut<'static, Result<Option<Vec<u8>>, ducktape_host::contract::KeyRefusal>> {
        let name = name.to_owned();
        crate::os::on_key_store(move || {
            store::secret_get(&name).map_err(ducktape_host::contract::KeyRefusal::Denied)
        })
    }

    fn set(
        &self,
        name: &str,
        value: Option<Vec<u8>>,
    ) -> rt::Fut<'static, Result<(), ducktape_host::contract::KeyRefusal>> {
        let name = name.to_owned();
        crate::os::on_key_store(move || {
            let done = match &value {
                Some(value) => store::secret_set(&name, value),
                None => store::secret_remove(&name),
            };
            done.map_err(ducktape_host::contract::KeyRefusal::Denied)
        })
    }
}

#[cfg(target_os = "ios")]
pub(crate) fn wake_item(name: &str) -> KeyResult<Option<Vec<u8>>> {
    store::wake_item_get(name)
}

#[cfg(target_os = "ios")]
pub(crate) fn keep_wake_item(name: &str, bytes: &[u8]) -> KeyResult<()> {
    store::wake_item_set(name, bytes)
}

#[cfg(target_os = "android")]
pub(crate) fn wake_item(name: &str) -> KeyResult<Option<Vec<u8>>> {
    store::secret_get(name)
}

#[cfg(target_os = "android")]
pub(crate) fn keep_wake_item(name: &str, bytes: &[u8]) -> KeyResult<()> {
    store::secret_set(name, bytes)
}

/// The key a query is signed with while no key is seated
/// (`OsServices::reader`): a throwaway made per process, as the desktop's,
/// so a read is never linkable to this device.
#[cfg(not(target_arch = "wasm32"))]
pub struct Reader(ring::signature::Ed25519KeyPair);

#[cfg(not(target_arch = "wasm32"))]
impl Reader {
    /// A fresh key; `None` when the OS gives no randomness.
    pub fn new() -> Option<Self> {
        let random = ring::rand::SystemRandom::new();
        let document = ring::signature::Ed25519KeyPair::generate_pkcs8(&random).ok()?;
        ring::signature::Ed25519KeyPair::from_pkcs8(document.as_ref())
            .ok()
            .map(Self)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl noded_client::Signer for Reader {
    fn scheme(&self) -> abi::Scheme {
        abi::Scheme::Ed25519
    }

    fn public_key(&self) -> Vec<u8> {
        use ring::signature::KeyPair as _;
        self.0.public_key().as_ref().to_vec()
    }

    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, Result<Vec<u8>, noded_client::SignError>> {
        let signature = self
            .0
            .sign(&commonware_utils::union_unique(namespace, message));
        Box::pin(std::future::ready(Ok(signature.as_ref().to_vec())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_host::locale::Tongue;
    use noded_client::Signer as _;

    #[test]
    fn the_alias_and_its_keyring_are_the_expo_builds() {
        let documents = tempfile::tempdir().unwrap();
        let remotes = crate::os::dirs(documents.path(), documents.path()).remotes;
        assert_eq!(remotes, documents.path().join("remotes"));
        std::fs::create_dir_all(remotes.join("testkit")).unwrap();
        std::fs::write(remotes.join("testkit/network-founded"), "1").unwrap();
        let bind = |founded, genesis| {
            let disk = &noded_client::fs::Native;
            let bound = noded_client::keyring::bind(disk, &remotes, "testkit", founded, &genesis);
            futures::executor::block_on(bound).unwrap()
        };
        let first = bind(1, [1; 32]);
        assert_eq!(alias(&first), "ducktape:device-key:testkit");
        assert_eq!(bind(1, [1; 32]), first);
        assert_eq!(
            alias(&bind(1, [2; 32])),
            "ducktape:device-key:testkit#02020202"
        );
        assert_eq!(alias(&bind(2, [3; 32])), "ducktape:device-key:testkit+2");
    }

    #[test]
    fn every_store_word_reads_as_a_level_or_a_sentence() {
        for (word, level) in [
            ("secure-enclave", KeyLevel::SecureEnclave),
            ("keychain", KeyLevel::Keychain),
            ("strongbox", KeyLevel::KeystoreStrongBox),
            ("tee", KeyLevel::KeystoreTee),
            ("software", KeyLevel::KeystoreSoftware),
        ] {
            assert_eq!(level_of(word), Ok(level));
        }
        let unread = level_of("secure").unwrap_err();
        assert!(unread.of(Tongue::Korean).contains("`secure`"));
    }

    #[test]
    fn a_java_refusal_with_no_message_names_its_class() {
        assert_eq!(
            java_refusal("javax.crypto.AEADBadTagException", "<NULL>").of(Tongue::English),
            "The key store refused (AEADBadTagException)."
        );
        assert_eq!(
            java_refusal("javax/crypto/AEADBadTagException", "").of(Tongue::Korean),
            "키 저장소가 거부했습니다(AEADBadTagException)."
        );
        assert_eq!(
            java_refusal(
                "java.lang.IllegalStateException",
                "could not open the secret (AEADBadTagException)"
            )
            .of(Tongue::Korean),
            "키 저장소가 거부했습니다: could not open the secret (AEADBadTagException)"
        );
    }

    #[test]
    fn the_reader_signs_the_namespaced_message() {
        let reader = Reader::new().unwrap();
        let signature = futures::executor::block_on(reader.sign(b"ducktape", b"query")).unwrap();
        let public =
            ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, reader.public_key());
        public
            .verify(
                &commonware_utils::union_unique(b"ducktape", b"query"),
                &signature,
            )
            .unwrap();
        assert!(public.verify(b"query", &signature).is_err());
    }
}
