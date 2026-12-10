//! This browser's device key: an Ed25519 pair WebCrypto made with its private half not extractable, kept in IndexedDB's
//! `keys` store under its chain (`<name>+<founded>`), signing commonware's `union_unique(namespace, message)` as the node checks it.

use crate::idb;
use ducktape_host::contract::KeyRefusal;
use js_sys::{Array, Uint8Array};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{CryptoKey, CryptoKeyPair, IdbTransactionMode, SubtleCrypto};

const ALGORITHM: &str = "Ed25519";

thread_local! {
    static PRIVATE_HALVES: RefCell<HashMap<String, CryptoKey>> = RefCell::new(HashMap::new());
}

pub struct BrowserKey {
    keyring: String,
    public: [u8; 32],
}

pub async fn open(keyring: &str) -> Result<Arc<dyn noded_client::Signer>, KeyRefusal> {
    let pair = match kept(keyring).await.map_err(store_refused)? {
        Some(pair) => pair,
        None => made(keyring).await?,
    };
    seated(keyring, pair).await
}

pub async fn held(keyring: &str) -> Result<Option<Arc<dyn noded_client::Signer>>, KeyRefusal> {
    match kept(keyring).await.map_err(store_refused)? {
        Some(pair) => seated(keyring, pair).await.map(Some),
        None => Ok(None),
    }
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
    fn public_key(&self) -> [u8; 32] {
        self.public
    }

    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, Result<[u8; 64], noded_client::SignError>> {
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
            Uint8Array::new(&signature)
                .to_vec()
                .try_into()
                .map_err(|signature: Vec<u8>| {
                    noded_client::SignError(format!(
                        "The browser signed {} bytes, not 64.",
                        signature.len()
                    ))
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use commonware_codec::DecodeExt as _;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    async fn a_kept_key_reopens_and_signs_what_commonware_verifies() {
        crate::idb::open().await.expect("IndexedDB opens");
        let made = super::open("tests").await.expect("a key is made");
        super::PRIVATE_HALVES.with(|halves| halves.borrow_mut().clear());
        let reopened = super::open("tests").await.expect("the kept key opens");
        assert_eq!(made.public_key(), reopened.public_key());
        let private = super::PRIVATE_HALVES
            .with(|halves| halves.borrow().get("tests").cloned())
            .expect("its private half is held");
        assert!(!private.extractable());
        let signature = reopened
            .sign(b"ducktape", b"query")
            .await
            .expect("it signs");
        let public =
            commonware_cryptography::ed25519::PublicKey::decode(made.public_key().as_slice())
                .expect("a public key");
        let signature = commonware_cryptography::ed25519::Signature::decode(signature.as_slice())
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
