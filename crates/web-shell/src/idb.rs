//! The page's IndexedDB database, opened once before the host starts: the kept files' store and the device keys' store,
//! and each request awaited as a promise of its own.

use std::cell::OnceCell;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{IdbDatabase, IdbObjectStore, IdbRequest, IdbTransactionMode};

const DATABASE: &str = "ducktape";
const SCHEMA: u32 = 1;
pub const DISK: &str = "disk";
pub const KEYS: &str = "keys";

thread_local! {
    static OPENED: OnceCell<IdbDatabase> = const { OnceCell::new() };
    static UNWRITTEN: Closure<dyn Fn(web_sys::Event)> = Closure::new(|event: web_sys::Event| {
        web_sys::console::error_2(&"a kept file was not written to IndexedDB".into(), &event);
    });
}

pub async fn open() -> Result<(), JsValue> {
    if OPENED.with(|opened| opened.get().is_some()) {
        return Ok(());
    }
    let factory = crate::node::page()
        .indexed_db()?
        .ok_or_else(|| JsValue::from_str("this browser has no IndexedDB"))?;
    let opening = factory.open_with_u32(DATABASE, SCHEMA)?;
    let upgrading = opening.clone();
    let upgrade = Closure::once_into_js(move || {
        if let Ok(database) = upgrading.result() {
            made_stores(&database.unchecked_into());
        }
    });
    opening.set_onupgradeneeded(Some(upgrade.unchecked_ref()));
    let database: IdbDatabase = answered(opening.into()).await?.unchecked_into();
    OPENED.with(|opened| opened.get_or_init(|| database).clone());
    Ok(())
}

fn made_stores(database: &IdbDatabase) {
    for store in [DISK, KEYS] {
        if database.object_store_names().contains(store) {
            continue;
        }
        if let Err(error) = database.create_object_store(store) {
            web_sys::console::error_2(&format!("IndexedDB did not make `{store}`").into(), &error);
        }
    }
}

pub fn answered(request: IdbRequest) -> impl Future<Output = Result<JsValue, JsValue>> {
    let settled = JsFuture::from(js_sys::Promise::new(&mut |resolve, reject| {
        request.set_onsuccess(Some(&resolve));
        request.set_onerror(Some(&reject));
    }));
    async move {
        match settled.await {
            Ok(_) => request.result(),
            Err(event) => Err(request.error().ok().flatten().map_or(event, JsValue::from)),
        }
    }
}

pub fn store(name: &str, mode: IdbTransactionMode) -> Result<IdbObjectStore, JsValue> {
    let database = OPENED
        .with(|opened| opened.get().cloned())
        .ok_or_else(|| JsValue::from_str("IndexedDB is not open"))?;
    database
        .transaction_with_str_and_mode(name, mode)?
        .object_store(name)
}

pub fn written_through(name: &str) -> Result<IdbObjectStore, JsValue> {
    let store = store(name, IdbTransactionMode::Readwrite)?;
    UNWRITTEN.with(|unwritten| {
        store
            .transaction()
            .set_onerror(Some(unwritten.as_ref().unchecked_ref()))
    });
    Ok(store)
}
