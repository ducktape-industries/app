//! This computer's side of ending a network: the node workspace the app keeps and its node, the
//! network's key folder and device key, and its profile's folders.

use std::path::{Path, PathBuf};

use borsh::BorshDeserialize;
use ducktape_teardown::{Chain, Computer, Ended, Place, What, Workspace};

const DESCRIPTOR: &str = "network";

pub(crate) struct ThisComputer;

pub(crate) static THIS_COMPUTER: ThisComputer = ThisComputer;

#[derive(BorshDeserialize)]
struct Descriptor {
    network: String,
    time: u64,
    #[allow(dead_code)]
    block_time_ms: u64,
}

impl Computer for ThisComputer {
    fn profile(&self) -> Option<String> {
        super::app_dirs::profile_named().map(str::to_owned)
    }

    fn workspace(&self) -> rt::Fut<'static, Result<Option<Workspace>, String>> {
        Box::pin(async move {
            let path = super::local_node::workspace()?;
            rt::task::blocking(move || workspace_at(path))
                .await
                .map_err(|_| "reading the node's workspace did not finish".to_owned())?
        })
    }

    fn places(
        &self,
        chain: &Chain,
        profile: Option<&str>,
    ) -> rt::Fut<'static, Result<Vec<Place>, String>> {
        let chain = chain.clone();
        let profile = profile.map(str::to_owned);
        Box::pin(async move {
            let os = ducktape_host::contract::os();
            let remotes = os.dirs().remotes.clone();
            let keys =
                noded_client::keyring::bound(os.disk(), &remotes, &chain.name, chain.founded)?;
            let profile_dirs = match &profile {
                Some(profile) => super::app_dirs::profile_dirs(profile)?,
                None => Vec::new(),
            };
            rt::task::blocking(move || {
                let mut places = Vec::new();
                if let Some(keys) = keys {
                    places.push(place(What::Keys(remotes.join(&keys))));
                    places.push(Place {
                        what: What::DeviceKey(keys),
                        present: true,
                        bytes: 0,
                    });
                }
                let profiles = profile_dirs.into_iter().map(What::Profile).map(place);
                places.extend(profiles);
                places
            })
            .await
            .map_err(|_| "reading this network's folders did not finish".to_owned())
        })
    }

    fn leave(&self) -> rt::Fut<'static, Result<(), String>> {
        Box::pin(async move { super::local_node::left().await })
    }

    fn stop_node(&self) -> rt::Fut<'static, Result<(), String>> {
        Box::pin(async move { super::local_node::taken_off().await })
    }

    fn remove(&self, what: What) -> rt::Fut<'static, Result<Ended, String>> {
        Box::pin(async move {
            rt::task::blocking(move || removed(what))
                .await
                .map_err(|_| "deleting did not finish".to_owned())?
        })
    }
}

fn workspace_at(path: PathBuf) -> Result<Option<Workspace>, String> {
    let there = path.is_dir();
    if !there {
        return Ok(None);
    }
    let descriptor = path.join(DESCRIPTOR);
    let chain = match std::fs::read(&descriptor) {
        Ok(bytes) => {
            let read: Descriptor = abi::decode(&bytes)
                .map_err(|refusal| format!("{}: {}", descriptor.display(), refusal.sentence))?;
            Some(Chain {
                name: read.network,
                founded: read.time,
            })
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("{}: {error}", descriptor.display())),
    };
    let bytes = bytes_in(&path).unwrap_or_default();
    Ok(Some(Workspace { path, chain, bytes }))
}

fn place(what: What) -> Place {
    let path = match &what {
        What::Workspace(path) | What::Keys(path) | What::Profile(path) => Some(path.clone()),
        What::DeviceKey(_) => None,
    };
    let bytes = path.as_deref().and_then(bytes_in);
    Place {
        what,
        present: bytes.is_some(),
        bytes: bytes.unwrap_or_default(),
    }
}

fn bytes_in(path: &Path) -> Option<u64> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_dir() {
        return Some(meta.len());
    }
    let entries = std::fs::read_dir(path).ok()?;
    let inner = entries
        .flatten()
        .filter_map(|entry| bytes_in(&entry.path()));
    Some(inner.sum())
}

fn removed(what: What) -> Result<Ended, String> {
    let path = match what {
        What::DeviceKey(keyring) => {
            return super::device_key::forget(&keyring).map(|held| match held {
                true => Ended::Done,
                false => Ended::Gone,
            });
        }
        What::Workspace(path) | What::Keys(path) | What::Profile(path) => path,
    };
    match std::fs::remove_dir_all(&path) {
        Ok(()) => Ok(Ended::Done),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Ended::Gone),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workspace_names_the_chain_its_descriptor_holds_and_one_without_holds_none() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("local");
        std::fs::create_dir_all(&workspace).unwrap();
        let unmade = workspace_at(workspace.clone()).unwrap().unwrap();
        assert_eq!(unmade.chain, None);
        let descriptor = ("ending".to_owned(), 1_796_000_000_000u64, 500u64);
        std::fs::write(workspace.join(DESCRIPTOR), abi::encode(&descriptor)).unwrap();
        let made = workspace_at(workspace).unwrap().unwrap();
        let chain = Chain {
            name: "ending".to_owned(),
            founded: 1_796_000_000_000,
        };
        assert_eq!(made.chain, Some(chain));
        assert!(made.bytes > 0);
        assert_eq!(workspace_at(dir.path().join("none")).unwrap(), None);
    }

    #[test]
    fn a_folder_is_deleted_once_and_then_reads_as_gone() {
        let dir = tempfile::tempdir().unwrap();
        let keys = dir.path().join("remotes").join("ending");
        std::fs::create_dir_all(&keys).unwrap();
        std::fs::write(keys.join("network-founded"), b"1").unwrap();
        let found = place(What::Keys(keys.clone()));
        assert!(found.present);
        assert_eq!(found.bytes, 1);
        assert_eq!(removed(What::Keys(keys.clone())), Ok(Ended::Done));
        assert_eq!(removed(What::Keys(keys.clone())), Ok(Ended::Gone));
        assert!(!place(What::Keys(keys)).present);
    }
}
