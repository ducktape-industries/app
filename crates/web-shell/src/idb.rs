//! The page's IndexedDB databases, opened once before the host starts: the page's (kept files, device keys) and the
//! secrets' (sealed secrets, the key sealing them), each at its own schema, and each request awaited as a promise.

use std::cell::RefCell;
use std::collections::HashMap;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{IdbDatabase, IdbObjectStore, IdbRequest, IdbTransactionMode};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Database {
    name: &'static str,
    schema: u32,
}

#[derive(Clone, Copy)]
pub struct Store {
    database: Database,
    name: &'static str,
}

const PAGE: Database = Database {
    name: "ducktape",
    schema: 1,
};
const SECRETS: Database = Database {
    name: "ducktape-secrets",
    schema: 1,
};
pub const DISK: Store = Store {
    database: PAGE,
    name: "disk",
};
pub const KEYS: Store = Store {
    database: PAGE,
    name: "keys",
};
pub const SEALED: Store = Store {
    database: SECRETS,
    name: "sealed",
};
pub const SEALING: Store = Store {
    database: SECRETS,
    name: "sealing",
};
const STORES: [Store; 4] = [DISK, KEYS, SEALED, SEALING];

thread_local! {
    static OPENED: RefCell<HashMap<&'static str, IdbDatabase>> = RefCell::new(HashMap::new());
    static UNWRITTEN: Closure<dyn Fn(web_sys::Event)> = Closure::new(|event: web_sys::Event| {
        web_sys::console::error_2(&"a kept file was not written to IndexedDB".into(), &event);
    });
}

pub async fn open() -> Result<(), JsValue> {
    for database in [PAGE, SECRETS] {
        opened(database).await?;
    }
    Ok(())
}

async fn opened(database: Database) -> Result<(), JsValue> {
    if OPENED.with_borrow(|opened| opened.contains_key(database.name)) {
        return Ok(());
    }
    let factory = crate::node::page()
        .indexed_db()?
        .ok_or_else(|| JsValue::from_str("this browser has no IndexedDB"))?;
    let opening = factory.open_with_u32(database.name, database.schema)?;
    let upgrading = opening.clone();
    let upgrade = Closure::once_into_js(move || {
        if let Ok(opened) = upgrading.result() {
            made_stores(database, &opened.unchecked_into());
        }
    });
    opening.set_onupgradeneeded(Some(upgrade.unchecked_ref()));
    let opened: IdbDatabase = answered(opening.into()).await?.unchecked_into();
    OPENED.with_borrow_mut(|all| all.entry(database.name).or_insert(opened).clone());
    Ok(())
}

fn made_stores(database: Database, opened: &IdbDatabase) {
    for store in STORES.iter().filter(|store| store.database == database) {
        if opened.object_store_names().contains(store.name) {
            continue;
        }
        if let Err(error) = opened.create_object_store(store.name) {
            web_sys::console::error_2(
                &format!("IndexedDB did not make `{}`", store.name).into(),
                &error,
            );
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

pub fn store(store: Store, mode: IdbTransactionMode) -> Result<IdbObjectStore, JsValue> {
    let database = OPENED
        .with_borrow(|opened| opened.get(store.database.name).cloned())
        .ok_or_else(|| JsValue::from_str("IndexedDB is not open"))?;
    database
        .transaction_with_str_and_mode(store.name, mode)?
        .object_store(store.name)
}

pub fn written_through(name: Store) -> Result<IdbObjectStore, JsValue> {
    let store = store(name, IdbTransactionMode::Readwrite)?;
    UNWRITTEN.with(|unwritten| {
        store
            .transaction()
            .set_onerror(Some(unwritten.as_ref().unchecked_ref()))
    });
    Ok(store)
}
