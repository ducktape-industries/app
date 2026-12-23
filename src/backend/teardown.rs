//! This computer's side of ending a network: the node workspace whose descriptor names it and its
//! node, and the network's key folder and device key.

use std::path::{Path, PathBuf};

use ducktape_host::locale::{Phrase, phrase};
use ducktape_teardown::{Chain, Computer, Ended, Found, Place, What, Why};

pub(crate) struct ThisComputer;

pub(crate) static THIS_COMPUTER: ThisComputer = ThisComputer;

impl Computer for ThisComputer {
    fn workspace(&self, chain: &Chain) -> rt::Fut<'static, Result<Found, Phrase>> {
        let chain = chain.clone();
        Box::pin(async move {
            let reading = move || {
                let kept = super::local_node::workspaces();
                kept.map(|kept| workspace_of(kept, &chain))
            };
            rt::task::blocking(reading).await.map_err(|_| {
                phrase(
                    "reading the node workspaces did not finish",
                    "노드 작업 폴더 읽기를 마치지 못했습니다.",
                )
            })?
        })
    }

    fn size(&self, workspace: PathBuf) -> rt::Fut<'static, u64> {
        Box::pin(async move {
            let sizing = move || bytes_in(&workspace).unwrap_or_default();
            rt::task::blocking(sizing).await.unwrap_or_default()
        })
    }

    fn node_key(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Vec<u8>, Phrase>> {
        Box::pin(async move {
            rt::task::blocking(move || super::invite::public_key_in(&workspace))
                .await
                .map_err(|_| {
                    phrase(
                        "reading the node's key did not finish",
                        "노드 키 읽기를 마치지 못했습니다.",
                    )
                })?
        })
    }

    fn places(&self, chain: &Chain) -> rt::Fut<'static, Vec<Result<Place, Phrase>>> {
        let chain = chain.clone();
        Box::pin(async move {
            let os = ducktape_host::contract::os();
            let remotes = os.dirs().remotes.clone();
            let keys = noded_client::keyring::bound(
                os.disk(),
                &remotes,
                &chain.name,
                chain.founded,
                chain.genesis.as_ref(),
            );
            let halo = super::halos::folder_of(&chain.name, chain.founded).map_err(super::no_home);
            let looked = rt::task::blocking(move || {
                let mut places = Vec::new();
                match keys {
                    Ok(Some(keys)) => {
                        places.push(Ok(place(What::Keys(remotes.join(&keys)))));
                        places.push(Ok(Place {
                            what: What::DeviceKey(keys),
                            present: true,
                            bytes: 0,
                        }));
                    }
                    Ok(None) => {}
                    Err(why) => places.push(Err(why)),
                }
                match halo.map(|halo| place(What::Halo(halo))) {
                    Ok(halo) if halo.present => places.push(Ok(halo)),
                    Ok(_) => {}
                    Err(why) => places.push(Err(why)),
                }
                places
            });
            let unread = phrase(
                "reading this network's folders did not finish",
                "이 네트워크의 폴더 읽기를 마치지 못했습니다.",
            );
            looked.await.unwrap_or_else(|_| vec![Err(unread)])
        })
    }

    fn leave(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(async move { super::local_node::left(workspace).await })
    }

    fn stop_node(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(async move { super::local_node::taken_off(workspace).await })
    }

    fn remove(&self, what: What) -> rt::Fut<'static, Result<Ended, Why>> {
        Box::pin(async move {
            let workspace = match &what {
                What::Workspace(path) => Some(path.clone()),
                What::Keys(_) | What::DeviceKey(_) | What::Halo(_) => None,
            };
            let ended = rt::task::blocking(move || removed(what))
                .await
                .map_err(|_| "deleting did not finish".to_owned())??;
            if let Some(workspace) = workspace {
                ducktape_host::session::node_forgotten(workspace);
            }
            Ok(ended)
        })
    }
}

fn workspace_of(workspaces: Vec<PathBuf>, chain: &Chain) -> Found {
    let mut unsaid = Vec::new();
    for path in workspaces {
        match super::local_node::network_in(&path) {
            Ok(Some((name, founded))) if (&name, founded) == (&chain.name, chain.founded) => {
                return Found::Here(path);
            }
            Ok(_) => {}
            Err(why) => unsaid.push((path, why)),
        }
    }
    match unsaid.is_empty() {
        true => Found::Nowhere,
        false => Found::Unsaid(unsaid),
    }
}

fn place(what: What) -> Place {
    let path = match &what {
        What::Workspace(path) | What::Keys(path) | What::Halo(path) => Some(path.clone()),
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

fn removed(what: What) -> Result<Ended, Why> {
    let path = match what {
        What::DeviceKey(keyring) => {
            return Ok(match super::device_key::forget(&keyring)? {
                true => Ended::Done,
                false => Ended::Gone,
            });
        }
        What::Halo(path) => {
            super::halos::RUNS.stopped(&path);
            path
        }
        What::Workspace(path) | What::Keys(path) => path,
    };
    match std::fs::remove_dir_all(&path) {
        Ok(()) => Ok(Ended::Done),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Ended::Gone),
        Err(error) => {
            let why = Why::from(format!("{}: {error}", path.display()));
            Err(match error.kind() {
                std::io::ErrorKind::PermissionDenied => Why::NotAllowed,
                _ => why,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::local_node::DESCRIPTOR;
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
                genesis: None,
            };
            workspace_of(workspaces.clone(), &chain)
        };
        assert_eq!(found("ending", 1), Found::Here(local));
        assert_eq!(found("ending", 2), Found::Here(first.clone()));
        assert_eq!(found("other", 2), Found::Here(second));
        assert_eq!(found("other", 1), Found::Nowhere);
        assert!(bytes_in(&first).unwrap() > 0);
    }

    #[test]
    fn a_descriptor_that_does_not_decode_names_no_chain_and_is_told_only_where_none_does() {
        let dir = tempfile::tempdir().unwrap();
        let broken = dir.path().join("nodes").join("1a2b3c4d");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join(DESCRIPTOR), b"x").unwrap();
        let after = dir.path().join("nodes").join("5e6f7a8b");
        founded(&after, "ending", 1);
        let chain = Chain {
            name: "ending".to_owned(),
            founded: 1,
            genesis: None,
        };
        let found = workspace_of(vec![broken.clone(), after.clone()], &chain);
        assert_eq!(found, Found::Here(after));
        let Found::Unsaid(unsaid) = workspace_of(vec![broken.clone()], &chain) else {
            panic!("the workspace that does not read was not told");
        };
        let (path, why) = &unsaid[0];
        assert_eq!(*path, broken);
        let why = why.of(ducktape_host::locale::Tongue::English);
        let descriptor = broken.join(DESCRIPTOR).display().to_string();
        assert!(why.contains(&descriptor), "{why}");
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
