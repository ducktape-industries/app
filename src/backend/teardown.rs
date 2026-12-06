//! This computer's side of ending a network: the node workspace whose descriptor names it and its
//! node, the network's key folder and device key, and its profile's folders.

use std::path::{Path, PathBuf};

use borsh::BorshDeserialize;
use ducktape_teardown::{Chain, Computer, Ended, Place, What, Workspace};

use super::local_node::DESCRIPTOR;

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

    fn workspace(&self, chain: &Chain) -> rt::Fut<'static, Result<Option<Workspace>, String>> {
        let chain = chain.clone();
        Box::pin(async move {
            let reading = move || workspace_of(super::local_node::workspaces()?, &chain);
            rt::task::blocking(reading)
                .await
                .map_err(|_| "reading the node workspaces did not finish".to_owned())?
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

    fn leave(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), String>> {
        Box::pin(async move { super::local_node::left(workspace).await })
    }

    fn stop_node(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), String>> {
        Box::pin(async move { super::local_node::taken_off(workspace).await })
    }

    fn remove(&self, what: What) -> rt::Fut<'static, Result<Ended, String>> {
        Box::pin(async move {
            rt::task::blocking(move || removed(what))
                .await
                .map_err(|_| "deleting did not finish".to_owned())?
        })
    }
}

fn workspace_of(workspaces: Vec<PathBuf>, chain: &Chain) -> Result<Option<Workspace>, String> {
    let mut unread = None;
    for path in workspaces {
        let names_it = match chain_in(&path) {
            Ok(held) => held.as_ref() == Some(chain),
            Err(error) => {
                unread.get_or_insert(error);
                false
            }
        };
        if names_it {
            let bytes = bytes_in(&path).unwrap_or_default();
            return Ok(Some(Workspace { path, bytes }));
        }
    }
    match unread {
        Some(error) => Err(error),
        None => Ok(None),
    }
}

fn chain_in(workspace: &Path) -> Result<Option<Chain>, String> {
    let descriptor = workspace.join(DESCRIPTOR);
    match std::fs::read(&descriptor) {
        Ok(bytes) => {
            let read: Descriptor = abi::decode(&bytes)
                .map_err(|refusal| format!("{}: {}", descriptor.display(), refusal.sentence))?;
            Ok(Some(Chain {
                name: read.network,
                founded: read.time,
            }))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", descriptor.display())),
    }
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

    fn founded(workspace: &Path, name: &str, founded: u64) {
        std::fs::create_dir_all(workspace).unwrap();
        let descriptor = (name.to_owned(), founded, 500u64);
        std::fs::write(workspace.join(DESCRIPTOR), abi::encode(&descriptor)).unwrap();
    }

    #[test]
    fn a_chain_ends_in_the_one_workspace_whose_descriptor_names_it_and_in_none_where_none_does() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("local");
        let (first, second, waiting) = (
            dir.path().join("nodes").join("1a2b3c4d"),
            dir.path().join("nodes").join("5e6f7a8b"),
            dir.path().join("nodes").join("9c0d1e2f"),
        );
        founded(&local, "ending", 1);
        founded(&first, "ending", 2);
        founded(&second, "other", 2);
        std::fs::create_dir_all(&waiting).unwrap();
        let workspaces = vec![local.clone(), first.clone(), second.clone(), waiting];
        let found = |name: &str, founded: u64| {
            let chain = Chain {
                name: name.to_owned(),
                founded,
            };
            let workspace = workspace_of(workspaces.clone(), &chain).unwrap();
            workspace.map(|workspace| workspace.path)
        };
        assert_eq!(found("ending", 1), Some(local));
        assert_eq!(found("ending", 2), Some(first.clone()));
        assert_eq!(found("other", 2), Some(second));
        assert_eq!(found("other", 1), None);
        let held = workspace_of(
            vec![first.clone()],
            &Chain {
                name: "ending".to_owned(),
                founded: 2,
            },
        );
        assert!(held.unwrap().unwrap().bytes > 0);
    }

    #[test]
    fn a_descriptor_that_does_not_decode_names_no_chain_and_is_refused_only_where_none_does() {
        let dir = tempfile::tempdir().unwrap();
        let broken = dir.path().join("nodes").join("1a2b3c4d");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join(DESCRIPTOR), b"x").unwrap();
        let after = dir.path().join("nodes").join("5e6f7a8b");
        founded(&after, "ending", 1);
        let chain = Chain {
            name: "ending".to_owned(),
            founded: 1,
        };
        let found = workspace_of(vec![broken.clone(), after.clone()], &chain).unwrap();
        assert_eq!(found.map(|workspace| workspace.path), Some(after));
        let refused = workspace_of(vec![broken.clone()], &chain).unwrap_err();
        assert!(
            refused.contains(&broken.join(DESCRIPTOR).display().to_string()),
            "{refused}"
        );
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
