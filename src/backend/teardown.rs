//! This computer's side of ending a network: the node workspace that holds it and its node, and the
//! network's key folder and device key.

use std::path::{Path, PathBuf};

use ducktape_host::locale::{Phrase, phrase};
use ducktape_teardown::{Chain, Computer, Ended, Found, Place, What, Why, Workspace};

use super::local_node::{held, workspace_of};

pub(crate) struct ThisComputer;

pub(crate) static THIS_COMPUTER: ThisComputer = ThisComputer;

impl Computer for ThisComputer {
    fn workspace(&self, chain: &Chain) -> rt::Fut<'static, Result<Found, Phrase>> {
        let network = (chain.name.clone(), chain.founded);
        Box::pin(async move { Ok(workspace_of(held().await?, &network)) })
    }

    fn sized(&self, path: PathBuf) -> rt::Fut<'static, Workspace> {
        Box::pin(async move {
            let stays = super::local_node::stays(&path);
            let frees = path.clone();
            let sizing = move || match stays {
                true => 0,
                false => bytes_in(&frees).unwrap_or_default(),
            };
            let bytes = rt::task::blocking(sizing).await.unwrap_or_default();
            Workspace { path, bytes, stays }
        })
    }

    fn node_key(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Vec<u8>, Phrase>> {
        Box::pin(async move { super::local_node::key_of(&workspace).await })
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
                What::Workspace(path) | What::LetGo(path) => Some(path.clone()),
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

fn place(what: What) -> Place {
    let path = match &what {
        What::Workspace(path) | What::Keys(path) | What::Halo(path) => Some(path.clone()),
        What::LetGo(_) | What::DeviceKey(_) => None,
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
        What::LetGo(path) => {
            return Ok(match super::local_node::let_go(&path)? {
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
    use super::*;

    #[test]
    fn a_folder_is_deleted_once_and_then_reads_as_gone() {
        let dir = tempfile::tempdir().unwrap();
        let keys = ducktape_home::remotes(dir.path()).join("ending");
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
