//! This browser's secrets (`contract::Secrets`): IndexedDB's secrets database, each value sealed with a WebCrypto AES-GCM key
//! not extractable kept beside them; unsealed whole before the host starts, held as `crate::held` says, written and re-read
//! in one order, and each landed write told to the page's other tabs, which re-read that name.

use crate::held::Held;
use crate::idb;
use ducktape_host::contract::{KeyRefusal, Secrets};
use js_sys::{Array, Object, Promise, Reflect, Uint8Array};
use rand::RngCore as _;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{BroadcastChannel, CryptoKey, IdbTransactionMode, MessageEvent, SubtleCrypto};

const SEALING_KEY: &str = "secrets";
const CHANNEL: &str = "ducktape-secrets";
const NONCE: usize = 12;

type Kept = Arc<Mutex<Held>>;

thread_local! {
    static SEALING: RefCell<Option<CryptoKey>> = const { RefCell::new(None) };
    static IN_ORDER: RefCell<Promise> = RefCell::new(Promise::resolve(&JsValue::UNDEFINED));
    static HEARD: RefCell<Option<Heard>> = const { RefCell::new(None) };
}

struct Heard {
    channel: BroadcastChannel,
    _told: Closure<dyn Fn(MessageEvent)>,
}

impl Drop for Heard {
    fn drop(&mut self) {
        self.channel.close();
    }
}

pub struct WebSecrets(Kept);

impl WebSecrets {
    pub async fn load() -> Result<Self, JsValue> {
        let key = sealing_key().await?;
        let store = idb::store(idb::SEALED, IdbTransactionMode::Readonly)?;
        let names = idb::answered(store.get_all_keys()?);
        let values = idb::answered(store.get_all()?);
        let names: Array = names.await?.unchecked_into();
        let values: Array = values.await?.unchecked_into();
        let mut kept = HashMap::new();
        for (name, value) in names.iter().zip(values.iter()) {
            let name = name
                .as_string()
                .ok_or_else(|| JsValue::from_str("a secret's name is not a string"))?;
            let sealed: Uint8Array = value.dyn_into()?;
            match unsealed(&key, &sealed.to_vec()).await {
                Ok(value) => kept.insert(name, value),
                Err(error) => {
                    web_sys::console::error_2(
                        &format!("the secret `{name}` does not unseal").into(),
                        &error,
                    );
                    None
                }
            };
        }
        SEALING.with(|sealing| *sealing.borrow_mut() = Some(key));
        let kept = Arc::new(Mutex::new(Held::loaded(kept)));
        heard(kept.clone())?;
        Ok(Self(kept))
    }
}

impl Secrets for WebSecrets {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, KeyRefusal> {
        Ok(locked(&self.0).get(name))
    }

    fn set(&self, name: &str, value: Option<&[u8]>) -> Result<(), KeyRefusal> {
        let value = value.map(<[u8]>::to_vec);
        let set = locked(&self.0).set(name, value.clone());
        let (kept, name) = (self.0.clone(), name.to_owned());
        in_order(format!("the secret `{name}` was not kept"), async move {
            let landing = written(&name, value.as_deref()).await;
            match &landing {
                Ok(()) => locked(&kept).landed(&name, set, value),
                Err(_) => locked(&kept).done(&name, set),
            }
            landing?;
            told_others(&name)
        });
        Ok(())
    }
}

fn locked(kept: &Kept) -> MutexGuard<'_, Held> {
    kept.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn heard(kept: Kept) -> Result<(), JsValue> {
    let channel = BroadcastChannel::new(CHANNEL)?;
    let told = Closure::new(move |event: MessageEvent| {
        if let Some(name) = event.data().as_string() {
            let kept = kept.clone();
            in_order(
                format!("the secret `{name}` another tab wrote was not read"),
                async move { reread(&kept, name).await },
            );
        }
    });
    channel.set_onmessage(Some(told.as_ref().unchecked_ref()));
    HEARD.with_borrow_mut(|heard| {
        *heard = Some(Heard {
            channel,
            _told: told,
        })
    });
    Ok(())
}

fn in_order(failure: String, step: impl Future<Output = Result<(), JsValue>> + 'static) {
    IN_ORDER.with(|last| {
        let before = last.borrow().clone();
        let after = wasm_bindgen_futures::future_to_promise(async move {
            let _settled_before = JsFuture::from(before).await;
            if let Err(error) = step.await {
                web_sys::console::error_2(&failure.into(), &error);
            }
            Ok(JsValue::UNDEFINED)
        });
        *last.borrow_mut() = after;
    });
}

#[cfg(test)]
fn settled() -> JsFuture {
    JsFuture::from(IN_ORDER.with(|last| last.borrow().clone()))
}

async fn written(name: &str, value: Option<&[u8]>) -> Result<(), JsValue> {
    let key = JsValue::from_str(name);
    let request = match value {
        Some(value) => {
            let sealed = Uint8Array::from(sealed(value).await?.as_slice());
            idb::store(idb::SEALED, IdbTransactionMode::Readwrite)?.put_with_key(&sealed, &key)?
        }
        None => idb::store(idb::SEALED, IdbTransactionMode::Readwrite)?.delete(&key)?,
    };
    idb::answered(request).await.map(drop)
}

fn told_others(name: &str) -> Result<(), JsValue> {
    HEARD.with_borrow(|heard| match heard {
        Some(heard) => heard.channel.post_message(&JsValue::from_str(name)),
        None => Ok(()),
    })
}

async fn reread(kept: &Kept, name: String) -> Result<(), JsValue> {
    let store = idb::store(idb::SEALED, IdbTransactionMode::Readonly)?;
    let found = idb::answered(store.get(&JsValue::from_str(&name))?).await?;
    if found.is_undefined() {
        locked(kept).read(&name, None);
        return Ok(());
    }
    let key = opened_key()?;
    let value = unsealed(&key, &found.dyn_into::<Uint8Array>()?.to_vec()).await?;
    locked(kept).read(&name, Some(value));
    Ok(())
}

async fn sealing_key() -> Result<CryptoKey, JsValue> {
    if let Some(kept) = kept_key().await? {
        return Ok(kept);
    }
    let algorithm = Object::new();
    Reflect::set(&algorithm, &"name".into(), &"AES-GCM".into())?;
    Reflect::set(&algorithm, &"length".into(), &256.into())?;
    let usages = Array::of2(&"encrypt".into(), &"decrypt".into());
    let made =
        JsFuture::from(subtle()?.generate_key_with_object(&algorithm, false, &usages)?).await?;
    let store = idb::store(idb::SEALING, IdbTransactionMode::Readwrite)?;
    let adding = store.add_with_key(&made, &JsValue::from_str(SEALING_KEY))?;
    let _kept_unless_another_tab_kept_one_first = idb::answered(adding).await;
    kept_key().await?.ok_or_else(|| {
        JsValue::from_str("the key store did not keep the secrets' key it was given")
    })
}

async fn kept_key() -> Result<Option<CryptoKey>, JsValue> {
    let store = idb::store(idb::SEALING, IdbTransactionMode::Readonly)?;
    let found = idb::answered(store.get(&JsValue::from_str(SEALING_KEY))?).await?;
    Ok((!found.is_undefined()).then(|| found.unchecked_into()))
}

fn opened_key() -> Result<CryptoKey, JsValue> {
    SEALING
        .with(|sealing| sealing.borrow().clone())
        .ok_or_else(|| JsValue::from_str("the secrets' key is not open"))
}

async fn sealed(value: &[u8]) -> Result<Vec<u8>, JsValue> {
    let key = opened_key()?;
    let mut nonce = [0u8; NONCE];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let sealing = subtle()?.encrypt_with_object_and_buffer_source(
        &gcm(&nonce)?,
        &key,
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
    use ducktape_host::contract::Secrets as _;
    use js_sys::{Promise, Uint8Array};
    use wasm_bindgen::{JsCast as _, JsValue};
    use wasm_bindgen_futures::JsFuture;
    use wasm_bindgen_test::wasm_bindgen_test;
    use web_sys::{BroadcastChannel, IdbTransactionMode};

    #[wasm_bindgen_test]
    async fn secrets_are_sealed_in_order_and_a_fresh_load_unseals_them() {
        idb::open().await.expect("IndexedDB opens");
        let secrets = WebSecrets::load().await.expect("the secrets load");
        let (kept, removed) = (
            "view-secret:t:aa01:chat:seal_2fdevice",
            "view-secret:t:aa01:chat:gone",
        );
        secrets.set(kept, Some(b"first")).expect("set");
        secrets.set(kept, Some(b"second")).expect("set again");
        secrets.set(removed, Some(b"kept a moment")).expect("set");
        secrets.set(removed, None).expect("removed");
        assert_eq!(secrets.get(kept).unwrap(), Some(b"second".to_vec()));
        super::settled().await.expect("every write landed");
        let reloaded = WebSecrets::load().await.expect("the secrets load again");
        assert_eq!(reloaded.get(kept).unwrap(), Some(b"second".to_vec()));
        assert_eq!(reloaded.get(removed).unwrap(), None);
        let store = idb::store(idb::SEALED, IdbTransactionMode::Readonly).expect("the store");
        let stored: Uint8Array = idb::answered(store.get(&JsValue::from_str(kept)).unwrap())
            .await
            .expect("read raw")
            .dyn_into()
            .expect("bytes");
        let stored = stored.to_vec();
        assert!(!stored.windows(6).any(|window| window == b"second"));
        let key = super::opened_key().expect("the key is open");
        assert!(!key.extractable());
    }

    #[wasm_bindgen_test]
    async fn what_another_tab_writes_or_removes_reaches_this_tab() {
        idb::open().await.expect("IndexedDB opens");
        let secrets = WebSecrets::load().await.expect("the secrets load");
        let name = "view-secret:t:aa01:browser:sync_2fdevice";
        let sealed = Uint8Array::from(super::sealed(b"theirs").await.expect("sealed").as_slice());
        let store = idb::store(idb::SEALED, IdbTransactionMode::Readwrite).expect("the store");
        let put = store
            .put_with_key(&sealed, &JsValue::from_str(name))
            .expect("put");
        idb::answered(put).await.expect("written as the other tab");
        told(name).await;
        super::settled().await.expect("re-read");
        assert_eq!(secrets.get(name).unwrap(), Some(b"theirs".to_vec()));
        let store = idb::store(idb::SEALED, IdbTransactionMode::Readwrite).expect("the store");
        let removed = store.delete(&JsValue::from_str(name)).expect("delete");
        idb::answered(removed)
            .await
            .expect("removed as the other tab");
        told(name).await;
        super::settled().await.expect("re-read");
        assert_eq!(secrets.get(name).unwrap(), None);
    }

    #[wasm_bindgen_test]
    async fn a_set_after_a_queued_re_read_of_its_name_is_what_this_tab_and_indexeddb_end_on() {
        idb::open().await.expect("IndexedDB opens");
        let secrets = WebSecrets::load().await.expect("the secrets load");
        let name = "view-secret:t:aa01:chat:seal_2fdevice";
        let sealed = Uint8Array::from(super::sealed(b"theirs").await.expect("sealed").as_slice());
        let store = idb::store(idb::SEALED, IdbTransactionMode::Readwrite).expect("the store");
        let put = store
            .put_with_key(&sealed, &JsValue::from_str(name))
            .expect("put");
        idb::answered(put).await.expect("written as the other tab");
        told(name).await;
        secrets
            .set(name, Some(b"ours"))
            .expect("set after the re-read was queued");
        super::settled().await.expect("re-read, then written");
        assert_eq!(secrets.get(name).unwrap(), Some(b"ours".to_vec()));
        let reloaded = WebSecrets::load().await.expect("the secrets load again");
        assert_eq!(reloaded.get(name).unwrap(), Some(b"ours".to_vec()));
    }

    async fn told(name: &str) {
        let other_tab = BroadcastChannel::new(super::CHANNEL).expect("the other tab's channel");
        let behind_this_tab =
            BroadcastChannel::new(super::CHANNEL).expect("a channel heard after this tab's");
        let delivered = JsFuture::from(Promise::new(&mut |resolve, _| {
            behind_this_tab.set_onmessage(Some(&resolve));
        }));
        other_tab
            .post_message(&JsValue::from_str(name))
            .expect("told");
        delivered.await.expect("delivered");
        other_tab.close();
        behind_this_tab.close();
    }
}
