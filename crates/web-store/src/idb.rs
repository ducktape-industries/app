//! This browser's IndexedDB databases, each at its own schema: the page's (kept files, device keys), the secrets' (sealed
//! secrets, the key sealing them), and the code's (what the page fetched to run). A write has landed when its transaction
//! completes; a database the browser closed is opened again, and one a newer Ducktape upgrades from another tab is let go
//! of. The three share the room the browser gives, and the code goes first: a node gives it again, and never a key.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    DomException, IdbDatabase, IdbFactory, IdbKeyRange, IdbObjectStore, IdbRequest,
    IdbTransactionMode,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Database {
    name: &'static str,
    schema: u32,
}

impl Database {
    /// What it holds is the person's, so a page without it stops: the code's comes again from any node.
    fn holds_the_persons(self) -> bool {
        self != FETCHED
    }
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
const FETCHED: Database = Database {
    name: "ducktape-code",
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
pub const CODE: Store = Store {
    database: FETCHED,
    name: "code",
};
const STORES: [Store; 5] = [DISK, KEYS, SEALED, SEALING, CODE];

/// What a browser calls the refusal of a tab or worker older than what opened these databases last.
pub const OUTDATED: &str = "VersionError";

/// An update of a database's schema, as whoever holds or opens it meets one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Update {
    /// An older tab or worker holds the database, so its opening here waits.
    Waits,
    /// A newer Ducktape took the database named: nothing more is read or kept here (`OUTDATED`).
    Taken(&'static str),
}

thread_local! {
    static OPENED: RefCell<HashMap<&'static str, IdbDatabase>> = RefCell::new(HashMap::new());
    static LET_GO: Cell<bool> = const { Cell::new(false) };
    static HEARS: Cell<Option<fn(Update)>> = const { Cell::new(None) };
}

/// `hears` is told of each update; a worker, which has no one to tell, only lets go.
pub fn hear(hears: fn(Update)) {
    HEARS.set(Some(hears));
}

fn tell(update: Update) {
    if let Some(hears) = HEARS.get() {
        hears(update);
    }
}

/// Opens what the person keeps. The code's opens as it is first read, for a page runs without it.
pub async fn open() -> Result<(), JsValue> {
    for database in [PAGE, SECRETS] {
        opened(database).await?;
    }
    Ok(())
}

async fn opened(database: Database) -> Result<IdbDatabase, JsValue> {
    if LET_GO.get() {
        return Err(outdated());
    }
    let held = || OPENED.with_borrow(|opened| opened.get(database.name).cloned());
    if let Some(opened) = held() {
        return Ok(opened);
    }
    let factory: IdbFactory = crate::of_this_scope("indexedDB")?
        .dyn_into()
        .map_err(|_| JsValue::from_str("this browser has no IndexedDB"))?;
    let opening = factory.open_with_u32(database.name, database.schema)?;
    let upgrading = opening.clone();
    let upgrade = Closure::once_into_js(move || {
        if let Ok(opened) = upgrading.result() {
            made_stores(database, &opened.unchecked_into());
        }
    });
    opening.set_onupgradeneeded(Some(upgrade.unchecked_ref()));
    let blocked = Closure::once_into_js(move || {
        if database.holds_the_persons() {
            tell(Update::Waits);
        }
    });
    opening.set_onblocked(Some(blocked.unchecked_ref()));
    let opened: IdbDatabase = answered(opening.into()).await?.unchecked_into();
    if let Some(opened_meanwhile) = held() {
        opened.close();
        return Ok(opened_meanwhile);
    }
    follow(database, &opened);
    OPENED.with_borrow_mut(|all| all.insert(database.name, opened.clone()));
    Ok(opened)
}

/// The refusal a tab that let its files go answers, as the browser itself would.
pub fn outdated() -> JsValue {
    named("a newer Ducktape keeps this browser's files now", OUTDATED)
}

/// A refusal by the name its reader knows it by, as the browser's own are.
pub(crate) fn named(said: &str, name: &str) -> JsValue {
    DomException::new_with_message_and_name(said, name).map_or_else(|error| error, Into::into)
}

fn follow(database: Database, opened: &IdbDatabase) {
    let closing = opened.clone();
    let upgraded = Closure::<dyn Fn()>::new(move || {
        closing.close();
        OPENED.with_borrow_mut(|all| all.remove(database.name));
        if database.holds_the_persons() {
            LET_GO.set(true);
            tell(Update::Taken(database.name));
        }
    });
    let closed = Closure::<dyn Fn()>::new(move || {
        OPENED.with_borrow_mut(|all| all.remove(database.name));
    });
    opened.set_onversionchange(Some(upgraded.as_ref().unchecked_ref()));
    opened.set_onclose(Some(closed.as_ref().unchecked_ref()));
    upgraded.forget();
    closed.forget();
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

pub fn name_of(error: &JsValue) -> String {
    error
        .dyn_ref::<DomException>()
        .map(DomException::name)
        .unwrap_or_default()
}

pub fn is_full(error: &JsValue) -> bool {
    name_of(error) == "QuotaExceededError"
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

pub async fn store(store: Store, mode: IdbTransactionMode) -> Result<IdbObjectStore, JsValue> {
    let database = opened(store.database).await?;
    database
        .transaction_with_str_and_mode(store.name, mode)?
        .object_store(store.name)
}

/// The end of the transaction `store` is in: nothing written in it is kept until it completes, and an abort (a full disk
/// aborts as it commits) keeps none of it.
pub fn landed(store: &IdbObjectStore) -> impl Future<Output = Result<(), JsValue>> + use<> {
    let transaction = store.transaction();
    let ended = JsFuture::from(js_sys::Promise::new(&mut |resolve, reject| {
        transaction.set_oncomplete(Some(&resolve));
        transaction.set_onabort(Some(&reject));
    }));
    async move {
        match ended.await {
            Ok(_) => Ok(()),
            Err(event) => Err(transaction.error().map_or(event, JsValue::from)),
        }
    }
}

/// `write`, made once more with the code let go of where the browser had no room for it.
pub async fn with_room<T, E>(
    is_full: impl Fn(&E) -> bool,
    write: impl AsyncFn() -> Result<T, E>,
) -> Result<T, E> {
    let written = write().await;
    if !written.as_ref().is_err_and(is_full) {
        return written;
    }
    if let Err(error) = cleared(CODE).await {
        web_sys::console::error_2(&"the kept code was not let go of".into(), &error);
    }
    write().await
}

async fn cleared(at: Store) -> Result<(), JsValue> {
    let store = store(at, IdbTransactionMode::Readwrite).await?;
    let landed = landed(&store);
    store.clear()?;
    landed.await
}

/// `value` kept under `name`, or what is there removed with none, once it has landed.
pub async fn put(at: Store, name: &str, value: Option<&JsValue>) -> Result<(), JsValue> {
    with_room(is_full, async || put_once(at, name, value).await).await
}

/// `put`, given up where the browser has no room.
pub async fn put_once(at: Store, name: &str, value: Option<&JsValue>) -> Result<(), JsValue> {
    let store = store(at, IdbTransactionMode::Readwrite).await?;
    let landed = landed(&store);
    let name = JsValue::from_str(name);
    match value {
        Some(value) => store.put_with_key(value, &name)?,
        None => store.delete(&name)?,
    };
    landed.await
}

pub async fn get(at: Store, name: &str) -> Result<Option<JsValue>, JsValue> {
    let store = store(at, IdbTransactionMode::Readonly).await?;
    let found = answered(store.get(&JsValue::from_str(name))?).await?;
    Ok((!found.is_undefined()).then_some(found))
}

/// `value` kept under `name` unless something is there already, and what is there then.
pub async fn first(at: Store, name: &str, value: &JsValue) -> Result<Option<JsValue>, JsValue> {
    if get(at, name).await?.is_none() {
        with_room(is_full, async || added(at, name, value).await).await?;
    }
    get(at, name).await
}

async fn added(at: Store, name: &str, value: &JsValue) -> Result<(), JsValue> {
    let store = store(at, IdbTransactionMode::Readwrite).await?;
    let landed = landed(&store);
    store.add_with_key(value, &JsValue::from_str(name))?;
    match landed.await {
        Err(refused) if name_of(&refused) != "ConstraintError" => Err(refused),
        _ => Ok(()),
    }
}

/// The names kept under the folder `name` is.
pub async fn names_within(at: Store, name: &str) -> Result<Vec<String>, JsValue> {
    let store = store(at, IdbTransactionMode::Readonly).await?;
    let names = answered(store.get_all_keys_with_key(&within(name)?)?).await?;
    let names: js_sys::Array = names.unchecked_into();
    Ok(names.iter().filter_map(|name| name.as_string()).collect())
}

/// `name` removed, and where it is a folder all that is under it.
pub async fn remove_whole(at: Store, name: &str) -> Result<(), JsValue> {
    let store = store(at, IdbTransactionMode::Readwrite).await?;
    let landed = landed(&store);
    store.delete(&JsValue::from_str(name))?;
    store.delete(&within(name)?)?;
    landed.await
}

fn within(folder: &str) -> Result<JsValue, JsValue> {
    const AFTER_A_SLASH: char = (b'/' + 1) as char;
    let from = JsValue::from_str(&format!("{folder}/"));
    let to = JsValue::from_str(&format!("{folder}{AFTER_A_SLASH}"));
    IdbKeyRange::bound_with_lower_open_and_upper_open(&from, &to, false, true).map(JsValue::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasm_bindgen_test::wasm_bindgen_test;

    thread_local! {
        static HEARD: RefCell<Vec<Update>> = const { RefCell::new(Vec::new()) };
    }

    #[wasm_bindgen_test]
    async fn a_newer_ducktape_in_another_tab_takes_the_files_and_this_one_keeps_nothing_more() {
        hear(|update| HEARD.with_borrow_mut(|heard| heard.push(update)));
        open().await.expect("this tab opens its files");
        let factory: IdbFactory = crate::of_this_scope("indexedDB").unwrap().unchecked_into();
        let newer = factory.open_with_u32(PAGE.name, PAGE.schema + 1).unwrap();
        let newer = answered(newer.into()).await.expect("not held up by us");
        let refused = put(DISK, "/web/config/outdated", None).await;
        let name = |refused: Result<(), JsValue>| name_of(&refused.expect_err("refused"));
        assert_eq!(name(refused), OUTDATED);
        assert_eq!(HEARD.take(), [Update::Taken(PAGE.name)]);
        LET_GO.set(false);
        let reopened = opened(PAGE).await.map(drop);
        assert_eq!(name(reopened), OUTDATED, "opened behind the newer");

        newer.unchecked_into::<IdbDatabase>().close();
        let deleted = factory.delete_database(PAGE.name).unwrap();
        answered(deleted.into()).await.expect("deleted");
        open().await.expect("this build's files open again");
    }

    #[wasm_bindgen_test]
    async fn what_the_person_keeps_takes_the_room_the_code_had() {
        let code = JsValue::from_str("code");
        put_once(CODE, "/cache/blobs/a", Some(&code)).await.unwrap();
        let tries = Cell::new(0);
        let write = async || {
            tries.set(tries.get() + 1);
            match get(CODE, "/cache/blobs/a").await? {
                Some(_) => Err(named("commit", "QuotaExceededError")),
                None => Ok(()),
            }
        };
        with_room(is_full, write).await.expect("made with room");
        assert_eq!(tries.replace(0), 2);
        let refuses = async || {
            tries.set(tries.get() + 1);
            Err::<(), _>(named("commit", "UnknownError"))
        };
        assert!(with_room(is_full, refuses).await.is_err());
        assert_eq!(tries.get(), 1, "only a full store is written to again");
    }

    #[wasm_bindgen_test]
    async fn a_folder_is_named_and_removed_with_all_under_it_and_nothing_beside_it() {
        let value = JsValue::from_str("code");
        for name in ["/of/a/1", "/of/a/b/2", "/of/a", "/of/ab/3", "/of/a0"] {
            put_once(CODE, name, Some(&value)).await.unwrap();
        }
        let named = names_within(CODE, "/of/a").await.unwrap();
        assert_eq!(named, ["/of/a/1", "/of/a/b/2"]);
        remove_whole(CODE, "/of/a").await.unwrap();
        let left = names_within(CODE, "/of").await.unwrap();
        assert_eq!(left, ["/of/a0", "/of/ab/3"]);
    }
}
