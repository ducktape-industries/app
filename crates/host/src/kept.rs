//! A record per network, by chain id, kept in one JSON file under the config folder: read once as
//! the shell starts (saying whether the file was there), and each record this instance changes asked of
//! the disk as it changes (`disk::change`), to be put into the file as it stands when it lands.
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::disk::{self, Records};

#[cfg(test)]
mod tests;

/// Each network's record of `R`, by chain id, as one JSON file keeps them.
pub struct Keeper<R> {
    path: Option<PathBuf>,
    networks: BTreeMap<String, R>,
    found: bool,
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
        }
    }

    pub fn found(&self) -> bool {
        self.found
    }

    pub fn of(&self, chain: &str) -> Option<&R> {
        self.networks.get(chain)
    }

    pub fn keep(&mut self, chain: &str, record: R) {
        if self.networks.get(chain) == Some(&record) {
            return;
        }
        match serde_json::to_value(&record) {
            Ok(value) => self.write(chain, Some(value)),
            Err(error) => {
                tracing::warn!(target: "ducktape::app", chain, %error, "a record was not kept")
            }
        }
        self.networks.insert(chain.to_owned(), record);
    }

    pub fn forget(&mut self, chain: &str) {
        if self.networks.remove(chain).is_some() {
            self.write(chain, None);
        }
    }

    pub fn records(&self) -> impl Iterator<Item = (&str, &R)> {
        self.networks
            .iter()
            .map(|(chain, record)| (chain.as_str(), record))
    }

    fn write(&self, chain: &str, record: Option<serde_json::Value>) {
        let Some(path) = &self.path else {
            return;
        };
        let chain = chain.to_owned();
        drop(disk::change(path, move |bytes| {
            let mut kept = match bytes {
                Some(bytes) => serde_json::from_slice(bytes).map_err(disk::unreadable)?,
                None => Records::new(),
            };
            match &record {
                Some(record) => kept.insert(chain.clone(), record.clone()),
                None => kept.remove(&chain),
            };
            Ok(Some(serde_json::to_vec_pretty(&kept)?))
        }));
    }
}
