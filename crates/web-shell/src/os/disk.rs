//! The browser's kept files: IndexedDB's `disk` store, a row a file, which every tab of the page writes. A change reads its
//! row and writes it in one transaction, which IndexedDB runs one at a time across tabs. What a tab reads at once is its
//! mirror: the rows as they last landed, in this tab or told by another, under its own changes still on their way.

use ducktape_host::locale::Phrase;
use ducktape_web_store::idb;
use js_sys::{Array, Uint8Array};
use noded_client::fs::{Answer, Bytes, Change, Disk, beside, made};
use noded_client::words::Told;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::oneshot;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::spawn_local;
use web_sys::{BroadcastChannel, IdbObjectStore, IdbTransactionMode, MessageEvent};

const CHANNEL: &str = "ducktape-disk";
const NOT_BYTES: Phrase = crate::sentences::what_this_browser_keeps_under;

pub struct WebDisk {
    mirror: Arc<Mutex<Mirror>>,
    tab: u64,
}

/// The files of a page opened by a link that only reads, kept no longer than the page: what this browser keeps for a
/// person who has an account in it is neither read nor changed.
#[derive(Default)]
pub struct Passing {
    kept: Mutex<HashMap<PathBuf, Vec<u8>>>,
    turns: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
}

impl Passing {
    fn keeps(&self, path: &Path, next: impl FnOnce(Bytes) -> Result<Rows>) -> Answer<bool> {
        let mut kept = locked(&self.kept);
        let rows = next(kept.get(path).cloned());
        let moved = rows.map(|rows| {
            let moves = !rows.is_empty();
            for (path, bytes) in rows {
                match bytes {
                    Some(bytes) => kept.insert(path, bytes),
                    None => kept.remove(&path),
                };
            }
            moves
        });
        Box::pin(std::future::ready(moved))
    }
}

impl Disk for Passing {
    fn read(&self, path: &Path) -> Result<Bytes> {
        Ok(locked(&self.kept).get(path).cloned())
    }

    fn latest(&self, path: &Path) -> Answer<Bytes> {
        Box::pin(std::future::ready(self.read(path)))
    }

    fn change(&self, path: &Path, _private: bool, change: Change) -> Answer<bool> {
        self.keeps(path, |kept| changed(path, &change, kept))
    }

    fn append(&self, path: &Path, bytes: Vec<u8>) -> Answer<bool> {
        self.keeps(path, |kept| {
            Ok(vec![(path.to_owned(), Some(appended(kept, &bytes)))])
        })
    }

    fn hold(&self, path: &Path) -> Answer<Box<dyn Send>> {
        let turn = locked(&self.turns)
            .entry(path.to_owned())
            .or_default()
            .clone();
        Box::pin(async move { Ok(Box::new(turn.lock_owned().await) as Box<dyn Send>) })
    }

    fn hold_if_free(&self, path: &Path) -> Answer<Option<Box<dyn Send>>> {
        let turn = locked(&self.turns)
            .entry(path.to_owned())
            .or_default()
            .clone();
        let held = (turn.try_lock_owned().ok()).map(|held| Box::new(held) as Box<dyn Send>);
        Box::pin(std::future::ready(Ok(held)))
    }
}

#[derive(Default)]
struct Mirror {
    landed: HashMap<PathBuf, Row>,
    going: Vec<(u64, Step)>,
    steps: u64,
}

/// A file's bytes, or none where its row is not bytes.
type Row = Option<Vec<u8>>;

/// What each path a step moves holds after it.
type Rows = Vec<(PathBuf, Bytes)>;

#[derive(Clone)]
enum Step {
    Change(PathBuf, Change),
    Append(PathBuf, Vec<u8>),
}

struct Heard {
    channel: BroadcastChannel,
    _told: Closure<dyn Fn(MessageEvent)>,
}

thread_local! {
    static HEARD: RefCell<HashMap<u64, Heard>> = RefCell::new(HashMap::new());
}

impl Drop for WebDisk {
    fn drop(&mut self) {
        let heard = HEARD.with_borrow_mut(|heard| heard.remove(&self.tab));
        if let Some(heard) = heard {
            heard.channel.close();
        }
    }
}

impl WebDisk {
    pub async fn load() -> std::result::Result<Self, JsValue> {
        let disk = Self {
            mirror: Arc::default(),
            tab: rand::random(),
        };
        disk.hear()?;
        let store = idb::store(idb::DISK, IdbTransactionMode::Readonly).await?;
        let paths = idb::answered(store.get_all_keys()?);
        let files = idb::answered(store.get_all()?);
        let paths: Array = paths.await?.unchecked_into();
        let files: Array = files.await?.unchecked_into();
        let rows = paths.iter().zip(files.iter());
        let rows = rows.filter_map(|(path, file)| Some((path.as_string()?.into(), row_of(file))));
        locked(&disk.mirror).landed.extend(rows);
        Ok(disk)
    }

    fn hear(&self) -> std::result::Result<(), JsValue> {
        let channel = BroadcastChannel::new(CHANNEL)?;
        let mirror = self.mirror.clone();
        let told = Closure::<dyn Fn(MessageEvent)>::new(move |event: MessageEvent| {
            let paths: Array = event.data().unchecked_into();
            for path in paths.iter().filter_map(|path| path.as_string()) {
                spawn_local(reread(mirror.clone(), path));
            }
        });
        channel.set_onmessage(Some(told.as_ref().unchecked_ref()));
        let heard = Heard {
            channel,
            _told: told,
        };
        HEARD.with_borrow_mut(|all| all.insert(self.tab, heard));
        Ok(())
    }

    fn begin(&self, step: Step) -> Answer<bool> {
        let (tell, told) = oneshot::channel();
        let (mirror, tab) = (self.mirror.clone(), self.tab);
        let nth = {
            let mut mirror = locked(&mirror);
            mirror.steps += 1;
            let nth = mirror.steps;
            mirror.going.push((nth, step.clone()));
            nth
        };
        spawn_local(async move {
            let landed = land(&step).await;
            let moved = {
                let mut mirror = locked(&mirror);
                mirror.going.retain(|(going, _)| *going != nth);
                landed.map(|rows| {
                    let paths: Vec<PathBuf> = rows.iter().map(|(path, _)| path.clone()).collect();
                    for (path, bytes) in rows {
                        mirror.put(path, bytes);
                    }
                    paths
                })
            };
            if let Ok(paths) = &moved {
                tell_others(tab, paths);
            }
            let _ = tell.send(moved.map(|paths| !paths.is_empty()));
        });
        ended(told)
    }
}

impl Mirror {
    fn put(&mut self, path: PathBuf, bytes: Bytes) {
        match bytes {
            Some(bytes) => self.landed.insert(path, Some(bytes)),
            None => self.landed.remove(&path),
        };
    }

    fn read(&self, path: &Path) -> Result<Bytes> {
        let landed = |path: &Path| match self.landed.get(path) {
            Some(Some(bytes)) => Ok(Some(bytes.clone())),
            Some(None) => Err(Error::other(Told(NOT_BYTES))),
            None => Ok(None),
        };
        let mut over: HashMap<PathBuf, Bytes> = HashMap::new();
        for (_, step) in &self.going {
            let kept = |path: &Path| over.get(path).cloned().map_or_else(|| landed(path), Ok);
            let rows = match step {
                Step::Change(path, change) => {
                    kept(path).and_then(|kept| changed(path, change, kept))
                }
                Step::Append(path, more) => {
                    kept(path).map(|kept| vec![(path.clone(), Some(appended(kept, more)))])
                }
            };
            over.extend(rows.into_iter().flatten());
        }
        over.remove(path).map_or_else(|| landed(path), Ok)
    }
}

impl Disk for WebDisk {
    fn read(&self, path: &Path) -> Result<Bytes> {
        locked(&self.mirror).read(path)
    }

    fn latest(&self, path: &Path) -> Answer<Bytes> {
        let (tell, told) = oneshot::channel();
        let path = path.to_owned();
        spawn_local(async move {
            let _ = tell.send(kept_now(&path).await);
        });
        ended(told)
    }

    fn change(&self, path: &Path, _private: bool, change: Change) -> Answer<bool> {
        self.begin(Step::Change(path.to_owned(), change))
    }

    fn append(&self, path: &Path, bytes: Vec<u8>) -> Answer<bool> {
        self.begin(Step::Append(path.to_owned(), bytes))
    }

    fn hold(&self, path: &Path) -> Answer<Box<dyn Send>> {
        let name = turn_at(path);
        Box::pin(async move {
            let turn = ducktape_web_store::turns::taken(&name).await;
            let turn = turn.map_err(|error| ungranted(&error))?;
            Ok(Box::new(turn) as Box<dyn Send>)
        })
    }

    fn hold_if_free(&self, path: &Path) -> Answer<Option<Box<dyn Send>>> {
        let name = turn_at(path);
        Box::pin(async move {
            let turn = ducktape_web_store::turns::taken_if_free(&name).await;
            let turn = turn.map_err(|error| ungranted(&error))?;
            Ok(turn.map(|turn| Box::new(turn) as Box<dyn Send>))
        })
    }
}

fn turn_at(path: &Path) -> String {
    format!("disk:{}", path.display())
}

fn ungranted(error: &JsValue) -> Error {
    Error::other(Told(phrase!(
        browser_gave_no_lock,
        why = super::said(error)
    )))
}

fn locked<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ended<T: 'static>(told: oneshot::Receiver<Result<T>>) -> Answer<T> {
    Box::pin(async move {
        let unended = || Error::other(Told(phrase!(page_ended_before_its_file)));
        told.await.unwrap_or_else(|_| Err(unended()))
    })
}

fn tell_others(tab: u64, paths: &[PathBuf]) {
    let paths: Array = (paths.iter().filter_map(|path| path.to_str()))
        .map(JsValue::from_str)
        .collect();
    HEARD.with_borrow(|heard| {
        if let Some(heard) = heard.get(&tab)
            && let Err(error) = heard.channel.post_message(&paths)
        {
            web_sys::console::error_2(&"other tabs were not told of a kept file".into(), &error);
        }
    });
}

async fn reread(mirror: Arc<Mutex<Mirror>>, path: String) {
    match idb::get(idb::DISK, &path).await {
        Ok(Some(row)) => {
            locked(&mirror).landed.insert(path.into(), row_of(row));
        }
        Ok(None) => {
            locked(&mirror).landed.remove(Path::new(&path));
        }
        Err(error) => {
            web_sys::console::error_2(&"a file another tab kept was not read".into(), &error);
        }
    }
}

fn row_of(row: JsValue) -> Row {
    let bytes = row.dyn_into::<Uint8Array>().ok();
    bytes.map(|bytes| bytes.to_vec())
}

fn changed(path: &Path, change: &Change, kept: Bytes) -> Result<Rows> {
    let made = made(change, kept.as_deref())?;
    let mut rows = Rows::new();
    if made.next != kept {
        rows.push((path.to_owned(), made.next));
    }
    if made.unread.is_some() {
        rows.push((beside(path, "bad"), kept));
    }
    Ok(rows)
}

fn appended(kept: Bytes, more: &[u8]) -> Vec<u8> {
    let mut whole = kept.unwrap_or_default();
    whole.extend_from_slice(more);
    whole
}

fn name_of(path: &Path) -> Result<&str> {
    let unnamed = || {
        let said = phrase!(kept_files_path_is_not);
        Error::new(ErrorKind::InvalidInput, Told(said))
    };
    path.to_str().ok_or_else(unnamed)
}

fn refused(error: JsValue) -> Error {
    let kind = match idb::is_full(&error) {
        true => ErrorKind::QuotaExceeded,
        false => ErrorKind::Other,
    };
    Error::new(kind, Told(super::said(&error)))
}

async fn kept_now(path: &Path) -> Result<Bytes> {
    let found = idb::get(idb::DISK, name_of(path)?).await.map_err(refused)?;
    bytes_of(found)
}

fn bytes_of(found: Option<JsValue>) -> Result<Bytes> {
    match found.map(row_of) {
        Some(Some(bytes)) => Ok(Some(bytes)),
        Some(None) => Err(Error::other(Told(NOT_BYTES))),
        None => Ok(None),
    }
}

async fn land(step: &Step) -> Result<Rows> {
    let is_full = |error: &Error| error.kind() == ErrorKind::QuotaExceeded;
    idb::with_room(is_full, async || land_once(step).await).await
}

/// `step` made in one transaction: the rows it moved, once they have landed.
async fn land_once(step: &Step) -> Result<Rows> {
    let store = idb::store(idb::DISK, IdbTransactionMode::Readwrite);
    let store = store.await.map_err(refused)?;
    let landed = idb::landed(&store);
    let rows = match rows(&store, step).await {
        Ok(rows) => rows,
        Err(error) => {
            let _ = store.transaction().abort();
            return Err(error);
        }
    };
    for (path, bytes) in &rows {
        let name = JsValue::from_str(name_of(path)?);
        let asked = match bytes {
            Some(bytes) => store.put_with_key(&Uint8Array::from(bytes.as_slice()), &name),
            None => store.delete(&name),
        };
        asked.map_err(refused)?;
    }
    landed.await.map_err(refused)?;
    Ok(rows)
}

async fn rows(store: &IdbObjectStore, step: &Step) -> Result<Rows> {
    Ok(match step {
        Step::Change(path, change) => {
            let kept = kept_in(store, path).await?;
            changed(path, change, kept)?
        }
        Step::Append(path, more) => {
            let kept = kept_in(store, path).await?;
            vec![(path.clone(), Some(appended(kept, more)))]
        }
    })
}

async fn kept_in(store: &IdbObjectStore, path: &Path) -> Result<Bytes> {
    let asked = store.get(&JsValue::from_str(name_of(path)?));
    let found = idb::answered(asked.map_err(refused)?).await;
    let found = found.map_err(refused)?;
    bytes_of((!found.is_undefined()).then_some(found))
}

#[cfg(test)]
mod tests;
