//! This browser's device key, kept in IndexedDB's `keys` store under the network's key directory: an ML-DSA-65 seed
//! sealed by a WebCrypto key that can't be extracted. The Ed25519 pair an earlier build kept is read, never made.

use super::faulted;
use ducktape_host::contract::KeyRefusal;
use ducktape_host::locale::{Both, phrase};
use ducktape_web_store::idb;
use js_sys::{Array, Object, Promise, Reflect, Uint8Array};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Crypto, CryptoKey, CryptoKeyPair, SubtleCrypto};

const ALGORITHM: &str = "Ed25519";

const NOT_KEPT: Both<&'static str> = Both::new(
    "This browser's key store did not keep the key it was given.",
    "이 브라우저의 키 저장소가 받은 키를 보관하지 않았습니다.",
);
const NOT_OPEN: Both<&'static str> = Both::new(
    "This browser's key isn't open.",
    "이 브라우저의 키가 열려 있지 않습니다.",
);

thread_local! {
    static PRIVATE_HALVES: RefCell<HashMap<String, CryptoKey>> = RefCell::new(HashMap::new());
    static SEALS: RefCell<HashMap<String, CryptoKey>> = RefCell::new(HashMap::new());
}

const SEAL: &str = "AES-GCM";
const IV_LEN: usize = 12;

pub struct BrowserKey {
    keyring: String,
    public: [u8; 32],
}

pub async fn open_classical(
    keyring: &str,
) -> Result<Option<Arc<dyn noded_client::Signer>>, KeyRefusal> {
    match idb::get(idb::KEYS, keyring).await.map_err(store_refused)? {
        Some(pair) => seated(keyring, pair.unchecked_into()).await.map(Some),
        None => Ok(None),
    }
}

async fn seated(
    keyring: &str,
    pair: CryptoKeyPair,
) -> Result<Arc<dyn noded_client::Signer>, KeyRefusal> {
    let public = public_half(&pair).await.map_err(|error| {
        KeyRefusal::Broken(faulted(
            "This browser's key has no public half it can read",
            "이 브라우저의 키에서 공개 키를 읽지 못했습니다",
            &error,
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

async fn public_half(pair: &CryptoKeyPair) -> Result<[u8; 32], JsValue> {
    let exporting = subtle()?.export_key("raw", &pair.get_public_key())?;
    let raw = Uint8Array::new(&JsFuture::from(exporting).await?).to_vec();
    raw.try_into()
        .map_err(|raw: Vec<u8>| JsValue::from_str(&format!("{} bytes, not 32", raw.len())))
}

/// The page's, or in the signing worker its own.
fn crypto() -> Result<Crypto, JsValue> {
    Reflect::get(&js_sys::global(), &"crypto".into()).map(JsCast::unchecked_into)
}

fn subtle() -> Result<SubtleCrypto, JsValue> {
    Ok(crypto()?.subtle())
}

/// What did not work, and under it what the browser said of it, in its own words.
fn store_refused(error: JsValue) -> KeyRefusal {
    KeyRefusal::Denied(faulted(
        "This browser's key store refused",
        "이 브라우저의 키 저장소가 거부했습니다",
        &error,
    ))
}

fn sign_refused(error: JsValue) -> noded_client::SignError {
    noded_client::SignError(faulted(
        "This browser's key did not sign",
        "이 브라우저의 키로 서명하지 못했습니다",
        &error,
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
            let private = private.ok_or_else(|| noded_client::SignError(NOT_OPEN.into()))?;
            let signing = subtle()
                .and_then(|subtle| {
                    subtle.sign_with_str_and_buffer_source(ALGORITHM, &private, &signed)
                })
                .map_err(sign_refused)?;
            let signature = JsFuture::from(signing).await.map_err(sign_refused)?;
            let signature = Uint8Array::new(&signature).to_vec();
            match signature.len() {
                64 => Ok(signature),
                length => Err(noded_client::SignError(phrase(
                    format!("The browser signed {length} bytes, not 64."),
                    format!("브라우저의 서명이 64바이트가 아니라 {length}바이트입니다."),
                ))),
            }
        })
    }
}

/// This browser's ML-DSA-65 key for a chain: its seed sealed by an AES-GCM
/// key WebCrypto made not extractable, both kept in IndexedDB's `keys` store,
/// the seed opened into memory only to sign, in a worker (`signer.js`).
pub struct MovedKey {
    keyring: String,
    sealed: Vec<u8>,
    public: Vec<u8>,
}

/// This browser's ML-DSA-65 key for `keyring`, where it keeps one.
pub async fn held(keyring: &str) -> Result<Option<Arc<dyn noded_client::Signer>>, KeyRefusal> {
    match idb::get(idb::KEYS, &seed_name(keyring))
        .await
        .map_err(store_refused)?
    {
        Some(_) => made(keyring).await.map(Some),
        None => Ok(None),
    }
}

/// This browser's ML-DSA-65 key for `keyring`, made and kept on first ask.
pub async fn made(keyring: &str) -> Result<Arc<dyn noded_client::Signer>, KeyRefusal> {
    BINDINGS.with(|bindings| open_signer(bindings, &wasm_bindgen::module()));
    let (seal_name, seed_name) = (format!("{keyring}#mldsa65-seal"), seed_name(keyring));
    let seal: CryptoKey = match idb::get(idb::KEYS, &seal_name)
        .await
        .map_err(store_refused)?
    {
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
    let sealed = match idb::get(idb::KEYS, &seed_name)
        .await
        .map_err(store_refused)?
    {
        Some(sealed) => Uint8Array::new(&sealed).to_vec(),
        None => {
            let mut seed = zeroize::Zeroizing::new([0u8; 32]);
            crypto()
                .and_then(|crypto| crypto.get_random_values_with_u8_array(seed.as_mut_slice()))
                .map_err(no_seal)?;
            let sealed = sealed_with(&seal, seed.as_slice()).await.map_err(no_seal)?;
            let kept = kept_first(&seed_name, &Uint8Array::from(sealed.as_slice())).await?;
            Uint8Array::new(&kept).to_vec()
        }
    };
    let seed = opened_with(&seal, &sealed).await.map_err(|error| {
        KeyRefusal::Broken(faulted(
            "This browser's key would not open",
            "이 브라우저의 키를 열지 못했습니다",
            &error,
        ))
    })?;
    let public = mldsa::SigningKey::from_seed(&seed).public_key();
    SEALS.with(|seals| seals.borrow_mut().insert(keyring.to_owned(), seal));
    Ok(Arc::new(MovedKey {
        keyring: keyring.to_owned(),
        sealed,
        public,
    }))
}

fn seed_name(keyring: &str) -> String {
    format!("{keyring}#mldsa65")
}

async fn kept_first(name: &str, value: &JsValue) -> Result<JsValue, KeyRefusal> {
    let kept = idb::first(idb::KEYS, name, value).await;
    kept.map_err(store_refused)?
        .ok_or_else(|| KeyRefusal::Broken(NOT_KEPT.into()))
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
    crypto()?.get_random_values_with_u8_array(&mut iv)?;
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
    KeyRefusal::NoStore(faulted(
        "This browser can't seal a key in WebCrypto, so it can't keep one to sign in with",
        "이 브라우저는 WebCrypto로 키를 봉인할 수 없어, 로그인에 쓸 키를 보관할 수 없습니다",
        &error,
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
            let seal = seal.ok_or_else(|| noded_client::SignError(NOT_OPEN.into()))?;
            let signing = BINDINGS.with(|bindings| {
                sign_apart(
                    bindings,
                    &wasm_bindgen::module(),
                    &seal,
                    self.sealed.clone(),
                    namespace.to_vec(),
                    message.to_vec(),
                )
            });
            let signature = JsFuture::from(signing).await.map_err(sign_refused)?;
            Ok(Uint8Array::new(&signature).to_vec())
        })
    }
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(thread_local_v2, js_namespace = ["import", "meta"], js_name = url)]
    static BINDINGS: String;
}

#[wasm_bindgen(module = "/src/os/signer.js")]
extern "C" {
    #[wasm_bindgen(js_name = openSigner)]
    fn open_signer(bindings: &str, module: &JsValue);
    #[wasm_bindgen(js_name = signApart)]
    fn sign_apart(
        bindings: &str,
        module: &JsValue,
        seal: &CryptoKey,
        sealed: Vec<u8>,
        namespace: Vec<u8>,
        message: Vec<u8>,
    ) -> Promise;
}

#[wasm_bindgen(js_name = signSealed)]
pub async fn sign_sealed(
    seal: CryptoKey,
    sealed: Vec<u8>,
    namespace: Vec<u8>,
    message: Vec<u8>,
) -> Result<Vec<u8>, JsValue> {
    let seed = opened_with(&seal, &sealed).await?;
    Ok(mldsa::SigningKey::from_seed(&seed).sign(&namespace, &message))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use commonware_codec::{Copying, DecodeExt as _};
    use wasm_bindgen_test::wasm_bindgen_test;

    async fn kept_by_an_earlier_build(keyring: &str) {
        let usages = Array::of2(&JsValue::from_str("sign"), &JsValue::from_str("verify"));
        let making = subtle()
            .and_then(|subtle| subtle.generate_key_with_str(ALGORITHM, false, &usages))
            .expect("Ed25519 in WebCrypto");
        let pair = JsFuture::from(making).await.expect("a pair");
        kept_first(keyring, &pair).await.expect("kept");
    }

    #[wasm_bindgen_test]
    async fn an_earlier_builds_key_reopens_and_signs_what_commonware_verifies() {
        idb::open().await.expect("IndexedDB opens");
        let none = open_classical("tests").await.expect("the store answers");
        assert!(none.is_none(), "a read made a key");
        kept_by_an_earlier_build("tests").await;
        let opened = open_classical("tests").await.expect("the kept key opens");
        let opened = opened.expect("held");
        let private = PRIVATE_HALVES
            .with(|halves| halves.borrow().get("tests").cloned())
            .expect("its private half is held");
        assert!(!private.extractable());
        let signature = opened.sign(b"ducktape", b"query").await.expect("it signs");
        let public = commonware_cryptography::ed25519::PublicKey::decode(Copying(
            opened.public_key().as_slice(),
        ))
        .expect("a public key");
        let signature =
            commonware_cryptography::ed25519::Signature::decode(Copying(signature.as_slice()))
                .expect("a signature");
        let verifies = |message: &[u8]| {
            commonware_cryptography::Verifier::verify(&public, b"ducktape", message, &signature)
        };
        assert!(verifies(b"query"));
        assert!(!verifies(b"other"));
    }

    /// Called by every test that opens a key, since one signing worker serves them all: wasm-bindgen's test page puts a
    /// `Worker` of its own over the page's, whose first message is lost.
    pub fn on_the_pages_own_workers() {
        let own = "globalThis.Worker = Worker.prototype.constructor";
        js_sys::Function::new_no_args(own)
            .call0(&JsValue::NULL)
            .expect("the page has workers");
    }

    #[wasm_bindgen_test]
    async fn signatures_asked_together_each_answer_for_their_own_message() {
        on_the_pages_own_workers();
        idb::open().await.expect("IndexedDB opens");
        let key = made("together").await.expect("a key is made");
        let messages: Vec<[u8; 1]> = (0..12).map(|message| [message]).collect();
        let asked = messages
            .iter()
            .map(|message| key.sign(b"ducktape", message));
        let signed = futures::future::join_all(asked).await;
        for (message, signature) in messages.iter().zip(signed) {
            let signature = signature.expect("it signs");
            let public = key.public_key();
            assert!(mldsa::verify(&public, b"ducktape", message, &signature));
        }
    }

    #[wasm_bindgen(inline_js = "
        export async function refusedWhereTheFileRunsTwice(bindings, module, seal, sealed) {
            const loaded = performance.getEntriesByType('resource').map(({ name }) => name);
            const file = loaded.find(name => name.endsWith('/signer.js'));
            const again = `export * from '${bindings}'; import '${file}?again';`;
            const importing = URL.createObjectURL(new Blob([again], { type: 'text/javascript' }));
            const worker = new Worker(file, { type: 'module', name: 'ducktape-signer' });
            worker.postMessage({ bindings: importing, module });
            const refusals = [];
            for (const id of [1, 2]) {
                const answered = new Promise(resolve => worker.onmessage = resolve);
                const empty = new Uint8Array();
                worker.postMessage({ id, seal, sealed, namespace: empty, message: empty });
                refusals.push((await answered).data.refused);
            }
            worker.terminate();
            return refusals.filter(refused => refused).join();
        }
    ")]
    extern "C" {
        #[wasm_bindgen(js_name = refusedWhereTheFileRunsTwice)]
        fn refused_where_the_file_runs_twice(
            bindings: &str,
            module: &JsValue,
            seal: &CryptoKey,
            sealed: &JsValue,
        ) -> Promise;
    }

    #[wasm_bindgen_test]
    async fn a_worker_whose_file_runs_again_as_its_bindings_import_it_goes_on_signing() {
        on_the_pages_own_workers();
        idb::open().await.expect("IndexedDB opens");
        made("again").await.expect("a key is made");
        let seal = SEALS.with(|seals| seals.borrow().get("again").cloned());
        let sealed = idb::get(idb::KEYS, &seed_name("again")).await;
        let (seal, sealed) = (seal.expect("its seal"), sealed.expect("the store answers"));
        let sealed = sealed.expect("its seed");
        let refused = BINDINGS.with(|bindings| {
            let module = wasm_bindgen::module();
            refused_where_the_file_runs_twice(bindings, &module, &seal, &sealed)
        });
        let refused = JsFuture::from(refused).await.expect("it answers twice");
        assert_eq!(refused.as_string().as_deref(), Some(""));
    }

    #[wasm_bindgen_test]
    async fn a_seed_that_does_not_open_is_refused_and_the_next_signature_is_made() {
        on_the_pages_own_workers();
        idb::open().await.expect("IndexedDB opens");
        let key = made("refused").await.expect("a key is made");
        let cut_short = MovedKey {
            keyring: "refused".into(),
            sealed: vec![0; 4],
            public: key.public_key(),
        };
        let refused = noded_client::Signer::sign(&cut_short, b"ducktape", b"query").await;
        assert!(refused.is_err());
        let signature = key.sign(b"ducktape", b"query").await.expect("it signs");
        let public = key.public_key();
        assert!(mldsa::verify(&public, b"ducktape", b"query", &signature));
    }

    #[wasm_bindgen_test]
    async fn a_new_browser_makes_one_mldsa_key_and_no_classical_one() {
        on_the_pages_own_workers();
        idb::open().await.expect("IndexedDB opens");
        let none = held("fresh").await.expect("the store answers");
        assert!(none.is_none(), "a read made a key");
        let first = made("fresh").await.expect("a key is made");
        assert_eq!(first.scheme(), abi::Scheme::MlDsa65);
        SEALS.with(|seals| seals.borrow_mut().clear());
        let again = held("fresh").await.expect("the kept key opens");
        assert_eq!(again.expect("held").public_key(), first.public_key());
        let classical = open_classical("fresh").await.expect("the store answers");
        assert!(classical.is_none(), "a new browser made a classical key");
        let signature = first.sign(b"ducktape", b"query").await.expect("it signs");
        assert!(mldsa::verify(
            &first.public_key(),
            b"ducktape",
            b"query",
            &signature
        ));
    }
}
