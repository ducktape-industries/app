//! This browser's secrets: IndexedDB's secrets database, each value sealed with a WebCrypto AES-GCM key not extractable
//! kept beside them, read and written there on each ask, so every tab and worker answers what the last one kept.

use crate::idb;
use js_sys::{Array, Object, Reflect, Uint8Array};
use rand::RngCore as _;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Crypto, CryptoKey, SubtleCrypto};

const SEALING_KEY: &str = "secrets";
const NONCE: usize = 12;

/// Why a secret was not read, never that there is none.
#[derive(Debug)]
pub enum Unread {
    /// The browser refused.
    Refused(JsValue),
    /// It is there and does not open.
    Broken(JsValue),
}

impl From<JsValue> for Unread {
    fn from(error: JsValue) -> Self {
        Self::Refused(error)
    }
}

impl From<Unread> for JsValue {
    fn from(unread: Unread) -> Self {
        match unread {
            Unread::Refused(error) | Unread::Broken(error) => error,
        }
    }
}

pub async fn get(name: &str) -> Result<Option<Vec<u8>>, Unread> {
    let Some(found) = idb::get(idb::SEALED, name).await? else {
        return Ok(None);
    };
    let key = sealing_key().await?;
    let opened = match found.dyn_into::<Uint8Array>() {
        Ok(sealed) => unsealed(&key, &sealed.to_vec()).await,
        Err(_) => Err("what is kept is not a sealed secret".into()),
    };
    opened.map(Some).map_err(Unread::Broken)
}

/// Keeps `value` for `name`, none for no secret, once it has landed.
pub async fn set(name: &str, value: Option<&[u8]>) -> Result<(), JsValue> {
    let Some(value) = value else {
        return idb::put(idb::SEALED, name, None).await;
    };
    let sealed = sealed(&sealing_key().await?, value).await?;
    let sealed = Uint8Array::from(sealed.as_slice());
    idb::put(idb::SEALED, name, Some(&sealed)).await
}

/// Keeps what `change` makes of `name`'s value, none to leave it, with no other change of it by any tab or worker in
/// between: opening a value awaits, which ends an IndexedDB transaction, so it is a turn that holds the two together.
pub async fn change(
    name: &str,
    change: impl FnOnce(Option<Vec<u8>>) -> Result<Option<Vec<u8>>, String>,
) -> Result<(), JsValue> {
    let _turn = crate::turns::taken(&format!("secret:{name}")).await?;
    match change(get(name).await?)? {
        Some(next) => set(name, Some(&next)).await,
        None => Ok(()),
    }
}

async fn sealing_key() -> Result<CryptoKey, JsValue> {
    if let Some(kept) = idb::get(idb::SEALING, SEALING_KEY).await? {
        return Ok(kept.unchecked_into());
    }
    let algorithm = Object::new();
    Reflect::set(&algorithm, &"name".into(), &"AES-GCM".into())?;
    Reflect::set(&algorithm, &"length".into(), &256.into())?;
    let usages = Array::of2(&"encrypt".into(), &"decrypt".into());
    let making = subtle()?.generate_key_with_object(&algorithm, false, &usages)?;
    let made = JsFuture::from(making).await?;
    let kept = idb::first(idb::SEALING, SEALING_KEY, &made).await?;
    kept.map(|key| key.unchecked_into())
        .ok_or_else(|| "the key store did not keep the secrets' key it was given".into())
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
    let crypto: Crypto = crate::of_this_scope("crypto")?.dyn_into()?;
    Ok(crypto.subtle())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    async fn a_secret_is_kept_sealed_read_back_and_removed() {
        let (kept, removed) = (
            "view-secret:t:aa01:chat:seal_2fdevice",
            "view-secret:t:aa01:chat:gone",
        );
        set(kept, Some(b"first")).await.expect("set");
        set(kept, Some(b"second")).await.expect("set again");
        set(removed, Some(b"kept a moment")).await.expect("set");
        set(removed, None).await.expect("removed");
        assert_eq!(get(kept).await.expect("read"), Some(b"second".to_vec()));
        assert_eq!(get(removed).await.expect("read"), None);
        let stored = idb::get(idb::SEALED, kept).await.expect("read raw");
        let stored: Uint8Array = stored.expect("there").dyn_into().expect("bytes");
        let stored = stored.to_vec();
        assert!(!stored.windows(6).any(|window| window == b"second"));
        let key = sealing_key().await.expect("the key is open");
        assert!(!key.extractable());
    }

    #[wasm_bindgen_test]
    async fn a_secret_that_does_not_open_is_refused_and_never_changed_as_if_it_were_none() {
        let name = "view-secret:t:aa01:chat:cut_2fshort";
        let cut = Uint8Array::from(&[7u8; 40][..]);
        idb::put(idb::SEALED, name, Some(&cut)).await.expect("put");
        let read = get(name).await;
        assert!(matches!(read, Err(Unread::Broken(_))), "{read:?}");
        let changed = change(name, |_| Ok(Some(b"over it".to_vec()))).await;
        assert!(changed.is_err());
        let still = idb::get(idb::SEALED, name).await.expect("read raw");
        let still: Uint8Array = still.expect("there").dyn_into().expect("bytes");
        assert_eq!(still.to_vec(), [7; 40]);
    }

    #[wasm_bindgen_test]
    async fn a_secret_kept_after_the_browser_cleared_them_all_opens_on_the_next_page() {
        let name = "push-networks";
        set(name, Some(b"before")).await.expect("set");
        for (store, item) in [(idb::SEALED, name), (idb::SEALING, SEALING_KEY)] {
            idb::put(store, item, None).await.expect("cleared");
        }
        set(name, Some(b"after")).await.expect("set again");
        let key = idb::get(idb::SEALING, SEALING_KEY).await.expect("read raw");
        assert!(key.is_some(), "sealed with a key no later page has");
        assert_eq!(get(name).await.expect("read"), Some(b"after".to_vec()));
    }

    #[wasm_bindgen_test]
    async fn two_changes_of_one_secret_at_once_are_both_kept() {
        let name = "push-seen:net#00000001";
        let adds = |mark: u8| {
            change(name, move |kept| {
                let mut kept = kept.unwrap_or_default();
                kept.push(mark);
                Ok(Some(kept))
            })
        };
        let (first, second) = futures::join!(adds(43), adds(45));
        first.and(second).expect("both land");
        let mut kept = get(name).await.expect("read").expect("there");
        kept.sort();
        assert_eq!(kept, [43, 45]);
        change(name, |_| Ok(None)).await.expect("left as it is");
        assert!(get(name).await.expect("read").is_some());
    }
}
