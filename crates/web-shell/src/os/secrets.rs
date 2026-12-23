//! This browser's secrets (`contract::Secrets`): IndexedDB's secrets database, each value sealed with a WebCrypto AES-GCM key
//! not extractable kept beside them, read and written there on each ask, so every tab answers what the last one kept.

use crate::idb;
use ducktape_host::contract::{KeyRefusal, Secrets};
use ducktape_host::disk::Why;
use js_sys::{Array, Object, Reflect, Uint8Array};
use rand::RngCore as _;
use std::cell::RefCell;
use std::path::Path;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{CryptoKey, SubtleCrypto};

const SEALING_KEY: &str = "secrets";
const NONCE: usize = 12;

thread_local! {
    static SEALING: RefCell<Option<CryptoKey>> = const { RefCell::new(None) };
}

pub struct WebSecrets;

impl Secrets for WebSecrets {
    fn get(&self, name: &str) -> rt::Fut<'static, Result<Option<Vec<u8>>, KeyRefusal>> {
        let name = name.to_owned();
        Box::pin(async move { kept(&name).await })
    }

    fn set(&self, name: &str, value: Option<Vec<u8>>) -> rt::Fut<'static, Result<(), KeyRefusal>> {
        let name = name.to_owned();
        Box::pin(async move {
            let landed = keep(&name, value.as_deref()).await;
            match &landed {
                Ok(()) => ducktape_host::disk::kept(Path::new(&name)),
                Err(error) => ducktape_host::disk::refused(Path::new(&name), why(error)),
            }
            landed.map_err(refused)
        })
    }
}

async fn kept(name: &str) -> Result<Option<Vec<u8>>, KeyRefusal> {
    let found = idb::get(idb::SEALED, name).await.map_err(refused)?;
    let Some(found) = found else {
        return Ok(None);
    };
    let key = sealing_key().await.map_err(refused)?;
    let opened = match found.dyn_into::<Uint8Array>() {
        Ok(sealed) => unsealed(&key, &sealed.to_vec()).await,
        Err(_) => Err(JsValue::from_str("what is kept is not a sealed secret")),
    };
    opened.map(Some).map_err(|error| {
        KeyRefusal::Broken(format!(
            "A secret this browser keeps does not open: {}",
            super::said(&error)
        ))
    })
}

async fn keep(name: &str, value: Option<&[u8]>) -> Result<(), JsValue> {
    let Some(value) = value else {
        return idb::put(idb::SEALED, name, None).await;
    };
    let sealed = sealed(&sealing_key().await?, value).await?;
    idb::put(
        idb::SEALED,
        name,
        Some(&Uint8Array::from(sealed.as_slice())),
    )
    .await
}

fn why(error: &JsValue) -> Why {
    match super::is_full(error) {
        true => Why::Full,
        false => Why::Said(super::said(error)),
    }
}

fn refused(error: JsValue) -> KeyRefusal {
    KeyRefusal::Denied(format!(
        "This browser's key store refused: {}",
        super::said(&error)
    ))
}

async fn sealing_key() -> Result<CryptoKey, JsValue> {
    if let Some(key) = SEALING.with_borrow(Clone::clone) {
        return Ok(key);
    }
    let key = match idb::get(idb::SEALING, SEALING_KEY).await? {
        Some(kept) => kept,
        None => {
            let algorithm = Object::new();
            Reflect::set(&algorithm, &"name".into(), &"AES-GCM".into())?;
            Reflect::set(&algorithm, &"length".into(), &256.into())?;
            let usages = Array::of2(&"encrypt".into(), &"decrypt".into());
            let making = subtle()?.generate_key_with_object(&algorithm, false, &usages)?;
            let made = JsFuture::from(making).await?;
            let kept = idb::first(idb::SEALING, SEALING_KEY, &made).await?;
            kept.ok_or_else(|| {
                JsValue::from_str("the key store did not keep the secrets' key it was given")
            })?
        }
    };
    let key: CryptoKey = key.unchecked_into();
    SEALING.with_borrow_mut(|sealing| *sealing = Some(key.clone()));
    Ok(key)
}

async fn sealed(key: &CryptoKey, value: &[u8]) -> Result<Vec<u8>, JsValue> {
    let mut nonce = [0u8; NONCE];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let sealing = subtle()?.encrypt_with_object_and_buffer_source(
        &gcm(&nonce)?,
        key,
        &Uint8Array::from(value),
    )?;
    let body = Uint8Array::new(&JsFuture::from(sealing).await?).to_vec();
    Ok([nonce.as_slice(), body.as_slice()].concat())
}

async fn unsealed(key: &CryptoKey, sealed: &[u8]) -> Result<Vec<u8>, JsValue> {
    let (nonce, body) = sealed
        .split_at_checked(NONCE)
        .ok_or_else(|| JsValue::from_str("a sealed secret is shorter than its nonce"))?;
    let opening = subtle()?.decrypt_with_object_and_buffer_source(
        &gcm(nonce)?,
        key,
        &Uint8Array::from(body),
    )?;
    Ok(Uint8Array::new(&JsFuture::from(opening).await?).to_vec())
}

fn gcm(nonce: &[u8]) -> Result<Object, JsValue> {
    let algorithm = Object::new();
    Reflect::set(&algorithm, &"name".into(), &"AES-GCM".into())?;
    Reflect::set(&algorithm, &"iv".into(), &Uint8Array::from(nonce))?;
    Ok(algorithm)
}

fn subtle() -> Result<SubtleCrypto, JsValue> {
    Ok(crate::node::page().crypto()?.subtle())
}

#[cfg(test)]
mod tests {
    use super::WebSecrets;
    use crate::idb;
    use ducktape_host::contract::{KeyRefusal, Secrets as _};
    use js_sys::Uint8Array;
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    async fn a_secret_is_kept_sealed_read_back_and_removed() {
        let (kept, removed) = (
            "view-secret:t:aa01:chat:seal_2fdevice",
            "view-secret:t:aa01:chat:gone",
        );
        let set = |name: &str, value: &[u8]| WebSecrets.set(name, Some(value.to_vec()));
        set(kept, b"first").await.expect("set");
        set(kept, b"second").await.expect("set again");
        set(removed, b"kept a moment").await.expect("set");
        WebSecrets.set(removed, None).await.expect("removed");
        assert_eq!(WebSecrets.get(kept).await, Ok(Some(b"second".to_vec())));
        assert_eq!(WebSecrets.get(removed).await, Ok(None));
        let stored = idb::get(idb::SEALED, kept).await.expect("read raw");
        let stored: Uint8Array = stored.expect("there").dyn_into().expect("bytes");
        let stored = stored.to_vec();
        assert!(!stored.windows(6).any(|window| window == b"second"));
        let key = super::sealing_key().await.expect("the key is open");
        assert!(!key.extractable());
    }

    #[wasm_bindgen_test]
    async fn a_secret_that_does_not_open_is_refused_and_never_reads_as_none() {
        let name = "view-secret:t:aa01:chat:cut_2fshort";
        let cut = Uint8Array::from(&[7u8; 40][..]);
        idb::put(idb::SEALED, name, Some(&cut)).await.expect("put");
        let read = WebSecrets.get(name).await;
        assert!(matches!(read, Err(KeyRefusal::Broken(_))), "{read:?}");
    }
}
