//! This browser's device key: an Ed25519 pair WebCrypto made with its private half not extractable, kept in IndexedDB's
//! `keys` store under its chain (`<name>+<founded>`), signing commonware's `union_unique(namespace, message)` as the node checks it.

use crate::idb;
use ducktape_host::contract::KeyRefusal;
use js_sys::{Array, Object, Reflect, Uint8Array};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{CryptoKey, CryptoKeyPair, IdbTransactionMode, SubtleCrypto};

const ALGORITHM: &str = "Ed25519";

thread_local! {
    static PRIVATE_HALVES: RefCell<HashMap<String, CryptoKey>> = RefCell::new(HashMap::new());
    static SEALS: RefCell<HashMap<String, CryptoKey>> = RefCell::new(HashMap::new());
}

const SEAL: &str = "AES-GCM";
const IV_LEN: usize = 12;

/// Whether an open makes the key when this browser keeps none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOpen {
    /// Opened, or made and kept on first ask.
    Made,
    /// Opened only if this browser already keeps it.
    Held,
}

pub struct BrowserKey {
    keyring: String,
    public: [u8; 32],
}

pub async fn open(
    keyring: &str,
    open: KeyOpen,
) -> Result<Option<Arc<dyn noded_client::Signer>>, KeyRefusal> {
    let pair = match (kept(keyring).await.map_err(store_refused)?, open) {
        (Some(pair), _) => pair,
        (None, KeyOpen::Held) => return Ok(None),
        (None, KeyOpen::Made) => made(keyring).await?,
    };
    seated(keyring, pair).await.map(Some)
}

async fn seated(
    keyring: &str,
    pair: CryptoKeyPair,
) -> Result<Arc<dyn noded_client::Signer>, KeyRefusal> {
    let public = public_half(&pair).await.map_err(|error| {
        KeyRefusal::Broken(format!(
            "This browser's key has no public half it can read: {}",
            super::said(&error)
        ))
    })?;
    PRIVATE_HALVES.with(|halves| {
        halves
            .borrow_mut()
            .insert(keyring.to_owned(), pair.get_private_key())
    });
    Ok(Arc::new(BrowserKey {
        keyring: keyring.to_owned(),
        public,
    }))
}

async fn kept(keyring: &str) -> Result<Option<CryptoKeyPair>, JsValue> {
    let store = idb::store(idb::KEYS, IdbTransactionMode::Readonly)?;
    let found = idb::answered(store.get(&JsValue::from_str(keyring))?).await?;
    Ok((!found.is_undefined()).then(|| found.unchecked_into()))
}

async fn made(keyring: &str) -> Result<CryptoKeyPair, KeyRefusal> {
    let usages = Array::of2(&JsValue::from_str("sign"), &JsValue::from_str("verify"));
    let making = subtle()
        .and_then(|subtle| subtle.generate_key_with_str(ALGORITHM, false, &usages))
        .map_err(no_ed25519)?;
    let pair = JsFuture::from(making).await.map_err(no_ed25519)?;
    let store = idb::store(idb::KEYS, IdbTransactionMode::Readwrite).map_err(store_refused)?;
    let adding = store
        .add_with_key(&pair, &JsValue::from_str(keyring))
        .map_err(store_refused)?;
    let _kept_unless_another_tab_kept_one_first = idb::answered(adding).await;
    kept(keyring).await.map_err(store_refused)?.ok_or_else(|| {
        KeyRefusal::Broken("This browser's key store did not keep the key it was given.".into())
    })
}

async fn public_half(pair: &CryptoKeyPair) -> Result<[u8; 32], JsValue> {
    let exporting = subtle()?.export_key("raw", &pair.get_public_key())?;
    let raw = Uint8Array::new(&JsFuture::from(exporting).await?).to_vec();
    raw.try_into()
        .map_err(|raw: Vec<u8>| JsValue::from_str(&format!("{} bytes, not 32", raw.len())))
}

fn subtle() -> Result<SubtleCrypto, JsValue> {
    Ok(crate::node::page().crypto()?.subtle())
}

fn store_refused(error: JsValue) -> KeyRefusal {
    KeyRefusal::Denied(format!(
        "This browser's key store refused: {}",
        super::said(&error)
    ))
}

fn no_ed25519(error: JsValue) -> KeyRefusal {
    KeyRefusal::NoStore(format!(
        "This browser can't make an Ed25519 key in WebCrypto, so it can't keep one to sign in with: {}",
        super::said(&error)
    ))
}

fn sign_refused(error: JsValue) -> noded_client::SignError {
    noded_client::SignError(format!(
        "This browser's key did not sign: {}",
        super::said(&error)
    ))
}

impl noded_client::Signer for BrowserKey {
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
        let signed =
            Uint8Array::from(commonware_utils::union_unique(namespace, message).as_slice());
        let private = PRIVATE_HALVES.with(|halves| halves.borrow().get(&self.keyring).cloned());
        Box::pin(async move {
            let private = private
                .ok_or_else(|| noded_client::SignError("This browser's key isn't open.".into()))?;
            let signing = subtle()
                .and_then(|subtle| {
                    subtle.sign_with_str_and_buffer_source(ALGORITHM, &private, &signed)
                })
                .map_err(sign_refused)?;
            let signature = JsFuture::from(signing).await.map_err(sign_refused)?;
            let signature = Uint8Array::new(&signature).to_vec();
            match signature.len() {
                64 => Ok(signature),
                length => Err(noded_client::SignError(format!(
                    "The browser signed {length} bytes, not 64."
                ))),
            }
        })
    }
}

/// This browser's ML-DSA-65 key for a chain: its seed sealed by an AES-GCM
/// key WebCrypto made not extractable, both kept in IndexedDB's `keys` store,
/// the seed opened into memory only to sign.
pub struct MovedKey {
    keyring: String,
    sealed: Vec<u8>,
    public: Vec<u8>,
}

pub async fn open_moved(
    keyring: &str,
    open: KeyOpen,
) -> Result<Option<Arc<dyn noded_client::Signer>>, KeyRefusal> {
    let (seal_name, seed_name) = (
        format!("{keyring}#mldsa65-seal"),
        format!("{keyring}#mldsa65"),
    );
    let held = kept_value(&seed_name)
        .await
        .map_err(store_refused)?
        .is_some();
    let absent = !held && open == KeyOpen::Held;
    if absent {
        return Ok(None);
    }
    let seal: CryptoKey = match kept_value(&seal_name).await.map_err(store_refused)? {
        Some(seal) => seal.unchecked_into(),
        None => {
            let making = subtle()
                .and_then(|subtle| {
                    subtle.generate_key_with_object(&seal_params(None)?, false, &seal_usages())
                })
                .map_err(no_seal)?;
            let seal = JsFuture::from(making).await.map_err(no_seal)?;
            kept_first(&seal_name, &seal).await?.unchecked_into()
        }
    };
    let sealed = match kept_value(&seed_name).await.map_err(store_refused)? {
        Some(sealed) => Uint8Array::new(&sealed).to_vec(),
        None => {
            let mut seed = zeroize::Zeroizing::new([0u8; 32]);
            crate::node::page()
                .crypto()
                .and_then(|crypto| crypto.get_random_values_with_u8_array(seed.as_mut_slice()))
                .map_err(no_seal)?;
            let sealed = sealed_with(&seal, seed.as_slice()).await.map_err(no_seal)?;
            let kept = kept_first(&seed_name, &Uint8Array::from(sealed.as_slice())).await?;
            Uint8Array::new(&kept).to_vec()
        }
    };
    let seed = opened_with(&seal, &sealed).await.map_err(|error| {
        KeyRefusal::Broken(format!(
            "This browser's key would not open: {}",
            super::said(&error)
        ))
    })?;
    let public = mldsa::SigningKey::from_seed(&seed).public_key();
    SEALS.with(|seals| seals.borrow_mut().insert(keyring.to_owned(), seal));
    Ok(Some(Arc::new(MovedKey {
        keyring: keyring.to_owned(),
        sealed,
        public,
    })))
}

async fn kept_value(name: &str) -> Result<Option<JsValue>, JsValue> {
    let store = idb::store(idb::KEYS, IdbTransactionMode::Readonly)?;
    let found = idb::answered(store.get(&JsValue::from_str(name))?).await?;
    Ok((!found.is_undefined()).then_some(found))
}

async fn kept_first(name: &str, value: &JsValue) -> Result<JsValue, KeyRefusal> {
    let store = idb::store(idb::KEYS, IdbTransactionMode::Readwrite).map_err(store_refused)?;
    let adding = store
        .add_with_key(value, &JsValue::from_str(name))
        .map_err(store_refused)?;
    let _kept_unless_another_tab_kept_one_first = idb::answered(adding).await;
    kept_value(name)
        .await
        .map_err(store_refused)?
        .ok_or_else(|| {
            KeyRefusal::Broken("This browser's key store did not keep the key it was given.".into())
        })
}

fn seal_params(iv: Option<&[u8]>) -> Result<Object, JsValue> {
    let params = Object::new();
    Reflect::set(&params, &"name".into(), &SEAL.into())?;
    match iv {
        Some(iv) => Reflect::set(&params, &"iv".into(), &Uint8Array::from(iv))?,
        None => Reflect::set(&params, &"length".into(), &256.into())?,
    };
    Ok(params)
}

fn seal_usages() -> Array {
    Array::of2(&JsValue::from_str("encrypt"), &JsValue::from_str("decrypt"))
}

async fn sealed_with(seal: &CryptoKey, seed: &[u8]) -> Result<Vec<u8>, JsValue> {
    let mut iv = [0u8; IV_LEN];
    crate::node::page()
        .crypto()?
        .get_random_values_with_u8_array(&mut iv)?;
    let sealing = subtle()?.encrypt_with_object_and_buffer_source(
        &seal_params(Some(&iv))?,
        seal,
        &Uint8Array::from(seed),
    )?;
    let sealed = Uint8Array::new(&JsFuture::from(sealing).await?).to_vec();
    Ok([iv.as_slice(), sealed.as_slice()].concat())
}

async fn opened_with(
    seal: &CryptoKey,
    sealed: &[u8],
) -> Result<zeroize::Zeroizing<[u8; 32]>, JsValue> {
    let (iv, sealed) = sealed
        .split_at_checked(IV_LEN)
        .ok_or_else(|| JsValue::from_str("the sealed key is cut short"))?;
    let opening = subtle()?.decrypt_with_object_and_buffer_source(
        &seal_params(Some(iv))?,
        seal,
        &Uint8Array::from(sealed),
    )?;
    let opened = Uint8Array::new(&JsFuture::from(opening).await?);
    let mut seed = zeroize::Zeroizing::new([0u8; 32]);
    if opened.length() as usize != seed.len() {
        return Err(JsValue::from_str("the sealed key is not 32 bytes"));
    }
    opened.copy_to(seed.as_mut_slice());
    opened.fill(0, 0, opened.length());
    Ok(seed)
}

fn no_seal(error: JsValue) -> KeyRefusal {
    KeyRefusal::NoStore(format!(
        "This browser can't seal a key in WebCrypto, so it can't keep one to sign in with: {}",
        super::said(&error)
    ))
}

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
        let seal = SEALS.with(|seals| seals.borrow().get(&self.keyring).cloned());
        Box::pin(async move {
            let seal = seal
                .ok_or_else(|| noded_client::SignError("This browser's key isn't open.".into()))?;
            let seed = opened_with(&seal, &self.sealed)
                .await
                .map_err(sign_refused)?;
            Ok(mldsa::SigningKey::from_seed(&seed).sign(namespace, message))
        })
    }
}

#[cfg(test)]
mod tests {
    use commonware_codec::{Copying, DecodeExt as _};
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    async fn a_kept_key_reopens_and_signs_what_commonware_verifies() {
        crate::idb::open().await.expect("IndexedDB opens");
        assert!(
            super::open("held-tests", super::KeyOpen::Held)
                .await
                .expect("the store answers")
                .is_none(),
            "a held open made a key"
        );
        let made = super::open("tests", super::KeyOpen::Made)
            .await
            .expect("a key is made")
            .expect("made");
        super::PRIVATE_HALVES.with(|halves| halves.borrow_mut().clear());
        let reopened = super::open("tests", super::KeyOpen::Held)
            .await
            .expect("the kept key opens")
            .expect("held");
        assert_eq!(made.public_key(), reopened.public_key());
        let private = super::PRIVATE_HALVES
            .with(|halves| halves.borrow().get("tests").cloned())
            .expect("its private half is held");
        assert!(!private.extractable());
        let signature = reopened
            .sign(b"ducktape", b"query")
            .await
            .expect("it signs");
        let public = commonware_cryptography::ed25519::PublicKey::decode(Copying(
            made.public_key().as_slice(),
        ))
        .expect("a public key");
        let signature =
            commonware_cryptography::ed25519::Signature::decode(Copying(signature.as_slice()))
                .expect("a signature");
        assert!(commonware_cryptography::Verifier::verify(
            &public,
            b"ducktape",
            b"query",
            &signature
        ));
        assert!(!commonware_cryptography::Verifier::verify(
            &public,
            b"ducktape",
            b"other",
            &signature
        ));
    }
}
