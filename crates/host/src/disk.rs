//! The device's kept files as the host changes them (`contract::OsServices::disk`): each change starts as it is asked,
//! and one the device refuses is owed (`owed`): asked again with the path's next change, and once the device takes any
//! other. Until then it stands (`unkept`), for the shell to say to the person.

use std::collections::{BTreeMap, HashMap};
use std::io::Result;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use futures::FutureExt as _;
use futures::future::BoxFuture;
use noded_client::fs::{Answer, Bytes, Change};
use tokio::sync::watch;

use owed::{Ask, Owed};

pub use noded_client::fs::beside;

mod owed;

/// Why the device keeps each thing it refused, by what it is.
pub type Unkept = BTreeMap<PathBuf, Why>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// It has no storage left.
    Full,
    Said(String),
}

impl From<&std::io::Error> for Why {
    fn from(error: &std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => Self::Full,
            _ => Self::Said(error.to_string()),
        }
    }
}

/// Records by name, as a JSON file keeps them.
pub type Records = serde_json::Map<String, serde_json::Value>;

/// How a change ends; dropped, the change goes on.
pub struct Landing(BoxFuture<'static, Result<bool>>);

impl Landing {
    fn at_once(ended: Result<bool>) -> Self {
        Self(Box::pin(std::future::ready(ended)))
    }

    /// How it ended, where it has: at once but in a browser.
    pub fn ended(self) -> Option<Result<bool>> {
        self.0.now_or_never()
    }

    /// Whether the device has not refused it.
    pub fn stands(self) -> bool {
        !matches!(self.ended(), Some(Err(_)))
    }
}

impl IntoFuture for Landing {
    type Output = Result<bool>;
    type IntoFuture = BoxFuture<'static, Result<bool>>;

    fn into_future(self) -> Self::IntoFuture {
        self.0
    }
}

fn unkept_things() -> &'static watch::Sender<Unkept> {
    static UNKEPT: OnceLock<watch::Sender<Unkept>> = OnceLock::new();
    UNKEPT.get_or_init(|| watch::channel(Unkept::new()).0)
}

/// What the device refuses to keep now.
pub fn unkept() -> watch::Receiver<Unkept> {
    unkept_things().subscribe()
}

/// The device refused to keep `what`.
pub fn refused(what: &Path, why: Why) {
    unkept_things().send_if_modified(|unkept| {
        if unkept.get(what) == Some(&why) {
            return false;
        }
        tracing::warn!(target: "ducktape::app", what = %what.display(), ?why, "not kept on this device");
        unkept.insert(what.to_owned(), why);
        true
    });
}

/// The device keeps `what`.
pub fn kept(what: &Path) {
    unkept_things().send_if_modified(|unkept| unkept.remove(what).is_some());
}

pub fn latest(path: &Path) -> Answer<Bytes> {
    crate::contract::os().disk().latest(path)
}

/// `change` kept at `path`, made from the bytes the device keeps there as it lands; ones it cannot read
/// ([`unreadable`]) are set aside as `<name>.bad`. Made once more over its own work, it leaves that as it is.
pub fn change(
    path: &Path,
    change: impl Fn(Option<&[u8]>) -> Result<Bytes> + Send + Sync + 'static,
) -> Landing {
    asked(path, false, Arc::new(change), None)
}

/// [`change`] of a file this user alone reads.
pub fn change_private(
    path: &Path,
    change: impl Fn(Option<&[u8]>) -> Result<Bytes> + Send + Sync + 'static,
) -> Landing {
    asked(path, true, Arc::new(change), None)
}

/// `bytes` after what `path` holds: records whose reader takes one it finds twice as one.
pub fn append(path: &Path, bytes: Vec<u8>) -> Landing {
    let bytes: Arc<[u8]> = bytes.into();
    let more = bytes.clone();
    let after = move |kept: Option<&[u8]>| Ok(Some([kept.unwrap_or_default(), &more].concat()));
    asked(path, false, Arc::new(after), Some(&bytes))
}

pub fn rename(from: &Path, to: &Path) -> Landing {
    landing(crate::contract::os().disk().rename(from, to), |ended| ended)
}

type Paths = HashMap<PathBuf, Arc<Mutex<Owed>>>;

fn paths() -> MutexGuard<'static, Paths> {
    static PATHS: OnceLock<Mutex<Paths>> = OnceLock::new();
    lock(PATHS.get_or_init(Mutex::default))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn asked(path: &Path, private: bool, change: Change, appended: Option<&[u8]>) -> Landing {
    let disk = crate::contract::os().disk();
    let owed = paths().entry(path.to_owned()).or_default().clone();
    let mut asking = lock(&owed);
    asking.private |= private;
    let ask = asking.asks(change);
    let answer = match appended.filter(|_| ask.is_one_change()) {
        Some(bytes) => disk.append(path, bytes.to_vec()),
        None => disk.change(path, asking.private, ask.change.clone()),
    };
    followed(path, &owed, asking, ask, answer, ask_again_what_is_refused)
}

/// The device took a change, so it may take what it refused.
fn ask_again_what_is_refused() {
    let unkept: Vec<PathBuf> = unkept_things().borrow().keys().cloned().collect();
    for path in unkept {
        let Some(owed) = paths().get(&path).cloned() else {
            continue;
        };
        let mut asking = lock(&owed);
        if let Some(ask) = asking.asks_again() {
            let disk = crate::contract::os().disk();
            let answer = disk.change(&path, asking.private, ask.change.clone());
            drop(followed(&path, &owed, asking, ask, answer, || ()));
        }
    }
}

fn followed(
    path: &Path,
    owed: &Arc<Mutex<Owed>>,
    mut asking: MutexGuard<'_, Owed>,
    ask: Ask,
    mut answer: Answer<bool>,
    once_kept: fn(),
) -> Landing {
    if let Some(ended) = (&mut answer).now_or_never() {
        settled(path, &mut asking, &ask, &ended);
        drop(asking);
        if ended.is_ok() {
            once_kept();
        }
        return Landing::at_once(ended);
    }
    drop(asking);
    let (path, owed) = (path.to_owned(), owed.clone());
    landing(answer, move |ended| {
        settled(&path, &mut lock(&owed), &ask, &ended);
        if ended.is_ok() {
            once_kept();
        }
        ended
    })
}

fn settled(path: &Path, owed: &mut Owed, ask: &Ask, ended: &Result<bool>) {
    owed.ended(ask, ended.is_ok());
    match ended {
        Ok(_) if owed.refuses() => {}
        Ok(_) => kept(path),
        Err(error) => refused(path, error.into()),
    }
}

fn landing(
    mut answer: Answer<bool>,
    told: impl FnOnce(Result<bool>) -> Result<bool> + Send + 'static,
) -> Landing {
    if let Some(ended) = (&mut answer).now_or_never() {
        return Landing::at_once(told(ended));
    }
    let (tell, ended) = tokio::sync::oneshot::channel();
    drop(rt::task::spawn(async move {
        let _ = tell.send(told(answer.await));
    }));
    Landing(Box::pin(async move {
        let ended = ended.await;
        ended.unwrap_or_else(|_| Err(std::io::Error::other("the change ended unanswered")))
    }))
}

/// The bytes at `path` through `parse`; ones that do not parse are set aside as `<name>.bad` and read as none.
pub async fn latest_or_set_aside<T, E: std::fmt::Display>(
    path: &Path,
    parse: impl Fn(&[u8]) -> std::result::Result<T, E> + Copy + Send + Sync + 'static,
) -> Result<Option<T>> {
    let Some(bytes) = latest(path).await? else {
        return Ok(None);
    };
    if let Ok(parsed) = parse(&bytes) {
        return Ok(Some(parsed));
    }
    set_aside(path, parse).await?;
    let now = latest(path).await?;
    Ok(now.and_then(|bytes| parse(&bytes).ok()))
}

/// What the device keeps at `path` as this lands, set aside as `<name>.bad` where it does not parse.
pub(crate) fn set_aside<T, E: std::fmt::Display>(
    path: &Path,
    parse: impl Fn(&[u8]) -> std::result::Result<T, E> + Send + Sync + 'static,
) -> Landing {
    change(path, move |kept| match kept.map(&parse) {
        Some(Err(error)) => Err(unreadable(error)),
        _ => Ok(kept.map(<[u8]>::to_vec)),
    })
}

/// What an instance changed in its records from `before` to `now`, made in the ones `kept` now holds.
pub fn carry_changes(kept: &mut Records, before: &Records, now: &Records) {
    kept.retain(|name, _| !before.contains_key(name) || now.contains_key(name));
    for (name, record) in now {
        if before.get(name) != Some(record) {
            kept.insert(name.clone(), record.clone());
        }
    }
}

/// What a change answers where it cannot read the bytes it is made from.
pub(crate) fn unreadable(error: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests;
