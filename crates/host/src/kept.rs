//! A record per network, by chain id, kept in one JSON file under the config folder: read once as
//! the shell starts (saying whether the file was there), and each record this instance changes put into
//! the file as it then stands, off the window thread, the newest waiting while one is written.
use gpui_kit::App;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::disk::{self, Landing, Records};

#[cfg(test)]
mod tests;

/// Each network's record of `R`, by chain id, as one JSON file keeps them.
pub struct Keeper<R> {
    path: Option<PathBuf>,
    networks: BTreeMap<String, R>,
    found: bool,
    unwritten: Arc<Unwritten>,
}

/// The records changed since the last write of the file, by chain id, none for one forgotten.
#[derive(Default)]
struct Unwritten {
    waiting: Mutex<Waiting>,
    /// Held while they are taken and asked of the device, so the newest are asked last.
    turn: Mutex<()>,
}

#[derive(Default)]
struct Waiting {
    records: BTreeMap<String, Option<serde_json::Value>>,
    writing: bool,
}

impl<R: Serialize + DeserializeOwned + PartialEq + 'static> Keeper<R> {
    pub fn load(file: &str) -> Self {
        Self::at(crate::backend::dirs().config.join(file))
    }

    pub fn at(path: PathBuf) -> Self {
        let read = crate::backend::read_or_set_aside(&path, |bytes| {
            serde_json::from_slice::<BTreeMap<String, R>>(bytes)
        });
        let (path, found, networks) = match read {
            Ok(networks) => (Some(path), networks.is_some(), networks.unwrap_or_default()),
            Err(error) => {
                tracing::warn!(target: "ducktape::app", path = %path.display(), %error, "a kept record is unreadable and nothing is kept in it");
                (None, true, BTreeMap::new())
            }
        };
        Self {
            path,
            networks,
            found,
            unwritten: Arc::default(),
        }
    }

    pub fn found(&self) -> bool {
        self.found
    }

    pub fn of(&self, chain: &str) -> Option<&R> {
        self.networks.get(chain)
    }

    pub fn keep(&mut self, chain: &str, record: R, cx: &App) {
        if self.networks.get(chain) == Some(&record) {
            return;
        }
        match serde_json::to_value(&record) {
            Ok(value) => self.write(chain, Some(value), cx),
            Err(error) => {
                tracing::warn!(target: "ducktape::app", chain, %error, "a record was not kept")
            }
        }
        self.networks.insert(chain.to_owned(), record);
    }

    pub fn forget(&mut self, chain: &str, cx: &App) {
        if self.networks.remove(chain).is_some() {
            self.write(chain, None, cx);
        }
    }

    pub fn records(&self) -> impl Iterator<Item = (&str, &R)> {
        self.networks
            .iter()
            .map(|(chain, record)| (chain.as_str(), record))
    }

    fn write(&self, chain: &str, record: Option<serde_json::Value>, cx: &App) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let mut waiting = lock(&self.unwritten.waiting);
        waiting.records.insert(chain.to_owned(), record);
        if std::mem::replace(&mut waiting.writing, true) {
            return;
        }
        drop(waiting);
        let unwritten = self.unwritten.clone();
        cx.background_executor()
            .spawn(async move {
                while let Some(landing) = unwritten.ask(&path) {
                    let _ = landing.await;
                }
            })
            .detach();
    }

    pub fn flush(&self) {
        let path = self.path.as_ref();
        let _ = path.and_then(|path| self.unwritten.ask(path));
    }
}

impl Unwritten {
    fn ask(&self, path: &Path) -> Option<Landing> {
        let _turn = lock(&self.turn);
        let records = {
            let mut waiting = lock(&self.waiting);
            waiting.writing = !waiting.records.is_empty();
            std::mem::take(&mut waiting.records)
        };
        if records.is_empty() {
            return None;
        }
        Some(disk::change(path, move |bytes| {
            let mut kept = match bytes {
                Some(bytes) => serde_json::from_slice(bytes).map_err(disk::unreadable)?,
                None => Records::new(),
            };
            for (chain, record) in &records {
                match record {
                    Some(record) => kept.insert(chain.clone(), record.clone()),
                    None => kept.remove(chain),
                };
            }
            Ok(Some(serde_json::to_vec_pretty(&kept)?))
        }))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
