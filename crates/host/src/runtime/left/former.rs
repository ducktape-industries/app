//! View states past the run they were left in, each sealed under a key the device's key store keeps: what stood open as
//! the app last went, and what a closed pane left: one of a build that kept each state as it was, which a start seals,
//! or of a view that keeps a person's words nowhere else. The instance that starts from it ends it, or a newer one.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use ducktape_locale::{Phrase, Tongue, phrase};
use mls_keys::mls_member::kept;
use noded_client::fs::atomic_write;
use rand::RngCore as _;

use crate::contract::{KeyRefusal, os};
use crate::runtime::{kernel, lock, store};

pub(super) const IN_TURN: &str = "left.former";
pub(super) const KEY: &str = "host-secret:left";
const AS_IT_WAS: &str = "left";
const SEALED: &str = "sealed";
const STOOD_OPEN: &str = "open";
const LABEL: &str = "left";
const TURN: &str = "left.turn";

type Key = [u8; 32];

/// What left a state for a run after its own.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Former {
    StoodOpen,
    Closed,
}

impl Former {
    fn kinds(self) -> &'static [&'static str] {
        match self {
            Self::StoodOpen => &[STOOD_OPEN],
            Self::Closed => &[AS_IT_WAS, SEALED],
        }
    }

    fn is_taken_up(self, path: &Path) -> bool {
        lock(taken_up()).contains(&(path.to_owned(), self))
    }
}

type TakenUp = Mutex<HashSet<(PathBuf, Former)>>;

fn taken_up() -> &'static TakenUp {
    static TAKEN_UP: OnceLock<TakenUp> = OnceLock::new();
    TAKEN_UP.get_or_init(Mutex::default)
}

pub(super) fn seal_in_turn(store: PathBuf) {
    kernel::in_turn(IN_TURN, move || async move {
        if let Err(why) = seal(&store, key_or_new(KEY)).await {
            tracing::warn!(target: "ducktape::app", why, "the view states an older build left are not sealed");
        }
    });
}

pub(super) async fn seal(
    store: &Path,
    key: impl Future<Output = Result<Key, KeyRefusal>>,
) -> Result<(), String> {
    let folders = store::left_folders(store, AS_IT_WAS);
    if folders.is_empty() {
        return Ok(());
    }
    let alone = os().disk().hold(&store.join(TURN)).await;
    let _alone = alone.map_err(|error| error.to_string())?;
    let copies: Vec<PathBuf> = folders.iter().flat_map(|of| copies_in(of)).collect();
    if !copies.is_empty() {
        let key = key.await.map_err(|refusal| for_the_log(&refusal))?;
        for copy in copies {
            if let Err(why) = seal_one(&key, &copy) {
                tracing::warn!(target: "ducktape::app", path = %copy.display(), why, "a view state an older build left is not sealed");
            }
        }
    }
    for folder in folders.iter().filter(|of| copies_in(of).is_empty()) {
        std::fs::remove_dir_all(folder).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn copies_in(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_none())
        .collect()
}

fn seal_one(key: &Key, copy: &Path) -> Result<(), String> {
    let state = std::fs::read(copy).map_err(|error| error.to_string())?;
    write_sealed(key, &state, &beside(copy, SEALED))?;
    std::fs::remove_file(copy).map_err(|error| error.to_string())
}

fn write_sealed(key: &Key, state: &[u8], to: &Path) -> Result<(), String> {
    let sealed = kept::seal(key, drawn()?, LABEL, state).ok_or("it does not seal")?;
    write(&sealed, to)
}

fn write(bytes: &[u8], to: &Path) -> Result<(), String> {
    let folder = to.parent().unwrap_or(to);
    let done = std::fs::create_dir_all(folder).and_then(|()| atomic_write(to, bytes, true));
    done.map_err(|error| error.to_string())
}

/// This run opens the place with the state it holds itself.
pub(super) fn keep_past_this_run(path: PathBuf, state: Vec<u8>) {
    take_up(path.clone(), Former::Closed);
    kernel::in_turn(IN_TURN, move || async move {
        if let Err(why) = keep_closed(key_held().await, &path, &state) {
            tracing::warn!(target: "ducktape::app", path = %path.display(), why, "what a closed pane left ends with this run");
        }
    });
}

pub(super) fn keep_closed(
    key: Result<Key, KeyRefusal>,
    path: &Path,
    state: &[u8],
) -> Result<(), String> {
    let as_it_was = beside(path, AS_IT_WAS);
    let sealed = key
        .map_err(|refusal| for_the_log(&refusal))
        .and_then(|key| write_sealed(&key, state, &beside(path, SEALED)));
    match sealed {
        Ok(()) => {
            let _ = std::fs::remove_file(as_it_was);
            Ok(())
        }
        Err(why) => {
            tracing::warn!(target: "ducktape::app", path = %path.display(), why, "what a closed pane left is not sealed");
            write(state, &as_it_was)
        }
    }
}

pub(super) fn keep(path: PathBuf, state: Vec<u8>) {
    lock(taken_up()).remove(&(path.clone(), Former::StoodOpen));
    kernel::in_turn(IN_TURN, move || async move {
        let sealed = match key_held().await {
            Ok(key) => write_sealed(&key, &state, &beside(&path, STOOD_OPEN)),
            Err(refusal) => Err(for_the_log(&refusal)),
        };
        if let Err(why) = sealed {
            tracing::warn!(target: "ducktape::app", path = %path.display(), why, "a view that stood open as the app went is not kept");
        }
    });
}

async fn key_held() -> Result<Key, KeyRefusal> {
    static HELD: tokio::sync::OnceCell<Key> = tokio::sync::OnceCell::const_new();
    HELD.get_or_try_init(|| key_or_new(KEY)).await.copied()
}

pub(super) fn beside(path: &Path, kind: &str) -> PathBuf {
    let folder = path.parent().unwrap_or(path).with_extension(kind);
    folder.join(path.file_name().unwrap_or_default())
}

pub(super) fn waits(path: &Path) -> bool {
    let waiting = [Former::StoodOpen, Former::Closed].into_iter();
    waiting
        .filter(|former| !former.is_taken_up(path))
        .flat_map(Former::kinds)
        .any(|kind| beside(path, kind).exists())
}

pub(super) async fn read(path: &Path) -> Option<(Former, Vec<u8>)> {
    let at = |kind| os().disk().read(&beside(path, kind)).ok().flatten();
    if !Former::StoodOpen.is_taken_up(path)
        && let Some(stood_open) = opened_aside(at(STOOD_OPEN)).await
    {
        return Some((Former::StoodOpen, stood_open));
    }
    if Former::Closed.is_taken_up(path) {
        return None;
    }
    let older = match at(AS_IT_WAS) {
        Some(as_it_was) => as_it_was,
        None => opened_aside(at(SEALED)).await?,
    };
    Some((Former::Closed, older))
}

async fn opened_aside(sealed: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let sealed = sealed?;
    let opened = rt::task::blocking_on(move || async move { opened(&sealed).await });
    opened.await.ok().flatten()
}

async fn opened(sealed: &[u8]) -> Option<Vec<u8>> {
    match key(KEY).await {
        Ok(key) => kept::open(&key?, LABEL, sealed),
        Err(refusal) => {
            let why = for_the_log(&refusal);
            tracing::warn!(target: "ducktape::app", why, "a view state kept from before this run does not open");
            None
        }
    }
}

pub(super) fn take_up(path: PathBuf, former: Former) {
    lock(taken_up()).insert((path, former));
}

pub(super) fn wait_again(path: PathBuf, former: Former) {
    lock(taken_up()).remove(&(path, former));
}

pub(super) fn forget(path: PathBuf, former: Former) {
    take_up(path.clone(), former);
    kernel::in_order(IN_TURN, move || {
        for kind in former.kinds() {
            let _ = std::fs::remove_file(beside(&path, kind));
        }
    });
}

async fn key(name: &str) -> Result<Option<Key>, KeyRefusal> {
    let kept = crate::secrets::read(name).await?;
    let key = kept.map(Key::try_from).transpose();
    key.map_err(|_| {
        KeyRefusal::Broken(phrase(
            "The key kept for closed panes is not a key.",
            "닫은 창을 위해 보관한 키가 올바른 키가 아닙니다.",
        ))
    })
}

fn for_the_log(refusal: &KeyRefusal) -> String {
    refusal.sentence().of(Tongue::English).to_string()
}

pub(super) async fn key_or_new(name: &str) -> Result<Key, KeyRefusal> {
    if let Some(key) = key(name).await? {
        return Ok(key);
    }
    let new: Key = drawn().map_err(|why| KeyRefusal::Denied(Phrase::as_is(why)))?;
    crate::secrets::keep(name, Some(new.to_vec())).await?;
    Ok(new)
}

fn drawn<const N: usize>() -> Result<[u8; N], String> {
    let mut drawn = [0; N];
    let filled = rand::rngs::OsRng.try_fill_bytes(&mut drawn);
    filled.map_err(|error| error.to_string())?;
    Ok(drawn)
}

#[cfg(test)]
pub(super) fn sealed_copy(path: &Path) -> PathBuf {
    beside(path, SEALED)
}

#[cfg(test)]
pub(super) fn a_run_begins_at(path: &Path) {
    lock(taken_up()).retain(|(taken, _)| taken != path);
}
