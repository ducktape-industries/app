//! This computer's side of ending a network: the node kept here for it and the halo the app runs, each asked and taken out
//! by its own key through core's own library, the node taken off as `ducktape remove` takes it, and the network's key
//! folder and device key, which are the app's.

use std::path::{Path, PathBuf};

use commonware_cryptography::ed25519::PrivateKey;
use ducktape_host::locale::{Phrase, phrase};
use ducktape_host::teardown::{
    Chain, Computer, Counted, Ended, Found, Over, Place, Tells, Told, What, Why, Workspace,
};
use node_client::Client;
use node_home::removal::{self, Refused};
use program_client::computer::Speaker;

use super::halos::{Door, RUNS};
use super::local_node::{held, is_written_in, workspace_of};

const CLIENT: &str = "ducktape";

pub(crate) struct ThisComputer;

pub(crate) static THIS_COMPUTER: ThisComputer = ThisComputer;

/// This computer as one network knows it: the node of it that is asked, by the key of what runs here, and every other key
/// this computer acts with there. Where only a halo runs here, it is asked at the halo's door.
struct Known {
    client: Client,
    door: Option<Door>,
    folder: PathBuf,
    key: PrivateKey,
    others: Vec<PrivateKey>,
}

impl Known {
    /// By the node kept here for the network, else by the halo the app runs for it, in the workspace `own`. `None` where
    /// neither has a key, or only a halo has and its network took it off the list: nothing here is of the network then.
    fn here(own: PathBuf, node: Option<PathBuf>) -> Result<Option<Known>, Why> {
        let halo = node_home::Workspace::at(&own);
        let is_taken_off = halo.unlisted().is_some();
        let halo = match halo.identity() {
            Ok(key) => Some(key),
            Err(node_home::Error::NoKey(_)) => None,
            Err(error) => return Err(error.to_string().into()),
        };
        let unread = |error: node_home::Error| Why::from(error.to_string());
        let (at, folder, key, others, door) = match (node, halo) {
            (Some(folder), halo) => {
                let node = node_home::Workspace::at(&folder);
                let at = format!("http://{}", node.http().map_err(unread)?);
                let beside = node.halo_beside().map_err(unread)?;
                let key = node.identity().map_err(unread)?;
                let others = beside.into_iter().chain(halo).collect();
                (at, folder, key, others, None)
            }
            (None, Some(key)) if !is_taken_off => {
                let door = RUNS.door_of(&own).ok_or(Why::HaloOff)?;
                (door.http.clone(), own, key, Vec::new(), Some(door))
            }
            (None, _) => return Ok(None),
        };
        Ok(Some(Known {
            client: Client::new(at).asking_as(key.clone()),
            door,
            folder,
            key,
            others,
        }))
    }

    async fn counted(&self) -> Result<Counted, Why> {
        let asked = removal::counted(&self.client, &self.key, &self.others);
        let counted = match &self.door {
            Some(door) => door.answered(asked).await?,
            None => asked.await,
        };
        Ok(match counted.map_err(|error| error.to_string())? {
            removal::Counted::Out => Counted::Out,
            removal::Counted::Last => Counted::Last,
            removal::Counted::In => Counted::In,
            removal::Counted::Awaited => Counted::Awaited,
        })
    }

    async fn leaves(&self) -> Result<(), Why> {
        let name = noded_client::wire::client();
        let speaker = Speaker {
            dir: &self.folder,
            client: &self.client,
            name: name.as_deref().unwrap_or(CLIENT),
        };
        let keys: Vec<&PrivateKey> = std::iter::once(&self.key).chain(&self.others).collect();
        let Err(refused) = speaker.takes_out(&keys).await else {
            return Ok(());
        };
        Err(match self.counted().await {
            Ok(Counted::Last) => Why::LastNow,
            _ => refused.to_string().into(),
        })
    }
}

async fn known(network: Chain, node: Option<PathBuf>) -> Result<Option<Known>, Why> {
    let own = super::halos::folder_of(&network.name, network.founded)?;
    let known = rt::task::blocking(move || Known::here(own, node)).await;
    known.map_err(|_| Why::from("reading this computer's keys did not finish"))?
}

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
                false => freed_in(&frees).unwrap_or_default(),
            };
            let bytes = rt::task::blocking(sizing).await.unwrap_or_default();
            Workspace { path, bytes, stays }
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

    fn counted(
        &self,
        network: &Chain,
        node: Option<PathBuf>,
    ) -> rt::Fut<'static, Result<Counted, Why>> {
        let known = known(network.clone(), node);
        Box::pin(async move {
            match known.await? {
                Some(known) => known.counted().await,
                None => Ok(Counted::Out),
            }
        })
    }

    fn leave(&self, network: &Chain, node: Option<PathBuf>) -> rt::Fut<'static, Result<(), Why>> {
        let known = known(network.clone(), node);
        Box::pin(async move {
            match known.await? {
                Some(known) => known.leaves().await,
                None => Ok(()),
            }
        })
    }

    fn take_off(
        &self,
        node: PathBuf,
        over: Over,
        tells: Tells,
    ) -> rt::Fut<'static, Result<Ended, Why>> {
        Box::pin(async move {
            let over = match over {
                Over::Nothing => removal::Over::Nothing,
                Over::ItsNetwork => removal::Over::ItsNetwork,
                Over::Anything => removal::Over::Anything,
            };
            let awaits = || {
                let _ = tells.unbounded_send(Told::Waits(Vec::new()));
            };
            let let_go = removal::let_go(&node_home::Workspace::at(&node), over, awaits).await;
            let_go.map_err(kept_by)?;
            let _ = tells.unbounded_send(Told::LetGo);
            ducktape_host::session::node_removed(node.clone()).await?;
            let ended = match super::local_node::stays(&node) {
                true => match super::local_node::let_go(node.clone()).await? {
                    true => Ended::Done,
                    false => Ended::Gone,
                },
                false => gone_with_its_folder(&node).await?,
            };
            ducktape_host::session::node_forgotten(node);
            Ok(ended)
        })
    }

    fn remove(&self, what: What) -> rt::Fut<'static, Result<Ended, Why>> {
        Box::pin(async move {
            let ended = rt::task::blocking(move || removed(what)).await;
            ended.map_err(|_| Why::from("deleting did not finish"))?
        })
    }
}

/// The node in a workspace the app made taken off as core takes it, and then the app's own mark there.
async fn gone_with_its_folder(node: &Path) -> Result<Ended, Why> {
    let anything = removal::Over::Anything;
    let by_core = removal::remove(&node_home::Workspace::at(node), anything, || {}).await;
    let had_a_node = match by_core {
        Ok(_) => true,
        Err(Refused::Nowhere(_)) => false,
        Err(refused) => return Err(kept_by(refused)),
    };
    let folder = node.to_path_buf();
    let rest = rt::task::blocking(move || emptied(&folder)).await;
    let rest = rest.map_err(|_| Why::from("deleting did not finish"))??;
    Ok(match (had_a_node, rest) {
        (true, Ended::Gone) => Ended::Done,
        (_, rest) => rest,
    })
}

fn kept_by(refused: Refused) -> Why {
    let logged = Why::from(refused.to_string());
    match refused {
        Refused::In => Why::LeavesFirst,
        Refused::Last => Why::LastNow,
        Refused::NotAllowed(_) => Why::NotAllowed,
        Refused::Nowhere(_) | Refused::Unasked(_) | Refused::Failed(_) => logged,
    }
}

fn place(what: What) -> Place {
    let bytes = match &what {
        What::Keys(path) => bytes_in(path),
        What::Halo(path) => is_written_in(path).then(|| freed_in(path)).flatten(),
        What::DeviceKey(_) => None,
    };
    Place {
        what,
        present: bytes.is_some(),
        bytes: bytes.unwrap_or_default(),
    }
}

/// What emptying a workspace frees: all of it but the files that stay there.
fn freed_in(workspace: &Path) -> Option<u64> {
    let whole = bytes_in(workspace)?;
    let stays = removal::stays(workspace).unwrap_or_default();
    let stays: u64 = stays.iter().filter_map(|path| bytes_in(path)).sum();
    Some(whole.saturating_sub(stays))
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
    match what {
        What::DeviceKey(keyring) => Ok(match super::device_key::forget(&keyring)? {
            true => Ended::Done,
            false => Ended::Gone,
        }),
        What::Halo(path) => {
            RUNS.stopped(&path);
            emptied(&path)
        }
        What::Keys(path) => deleted(&path),
    }
}

/// What a node, a halo and the app wrote in a workspace the app made, deleted. A person may keep files of their own
/// there, as in the folder a halo shows its programs, and those stay, as the sheet says.
fn emptied(workspace: &Path) -> Result<Ended, Why> {
    if !workspace.exists() {
        return Ok(Ended::Gone);
    }
    super::local_node::unmarked(workspace)?;
    removal::emptied(workspace).map_err(kept_by)?;
    Ok(Ended::Done)
}

fn deleted(folder: &Path) -> Result<Ended, Why> {
    match std::fs::remove_dir_all(folder) {
        Ok(()) => Ok(Ended::Done),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Ended::Gone),
        Err(error) => {
            let why = Why::from(format!("{}: {error}", folder.display()));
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

    fn a_halo_that_joined() -> (tempfile::TempDir, node_home::Workspace) {
        let dir = tempfile::tempdir().unwrap();
        let workspace = node_home::Workspace::at(dir.path());
        std::fs::write(workspace.identity_path(), "07".repeat(32)).unwrap();
        (dir, workspace)
    }

    #[tokio::test]
    async fn a_halo_away_from_its_network_is_said_to_be_and_is_never_waited_for() {
        let (dir, _) = a_halo_that_joined();
        let holds = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let http = format!("http://{}", holds.local_addr().unwrap());
        RUNS.stand_for_test(dir.path(), http, false);
        let known = Known::here(dir.path().to_owned(), None).unwrap().unwrap();
        assert_eq!(known.counted().await, Err(Why::HaloAway));
    }

    #[test]
    fn a_halo_its_network_took_off_is_no_computer_of_it_and_one_that_is_off_may_be() {
        let (dir, workspace) = a_halo_that_joined();
        let here = || Known::here(dir.path().to_owned(), None).map(|known| known.is_some());
        assert_eq!(here(), Err(Why::HaloOff));
        workspace.mark_unlisted(halo_node::GONE).unwrap();
        assert_eq!(here(), Ok(false));
    }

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

    #[test]
    fn a_halos_workspace_goes_but_for_what_its_person_put_there() {
        let dir = tempfile::tempdir().unwrap();
        let made = |name: &str| {
            let halo = dir.path().join(name);
            std::fs::create_dir_all(halo.join("placed").join("egress")).unwrap();
            std::fs::write(halo.join("identity.key"), b"").unwrap();
            halo
        };
        let halo = made("alone");
        assert_eq!(removed(What::Halo(halo.clone())), Ok(Ended::Done));
        assert!(!halo.exists());
        assert_eq!(removed(What::Halo(halo)), Ok(Ended::Gone));
        let halo = made("shared");
        let theirs = halo.join("outside").join("photos");
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::write(theirs.join("pond.jpg"), b"duck").unwrap();
        std::fs::write(halo.join("placed").join("egress").join("log"), b"it").unwrap();
        assert_eq!(place(What::Halo(halo.clone())).bytes, 2);
        assert_eq!(removed(What::Halo(halo.clone())), Ok(Ended::Done));
        assert_eq!(std::fs::read(theirs.join("pond.jpg")).unwrap(), b"duck");
        assert!(!halo.join("placed").exists());
        assert!(!halo.join("identity.key").exists());
        assert!(!place(What::Halo(halo)).present);
    }

    #[test]
    fn a_node_its_network_did_not_let_go_is_never_told_as_let_go_and_stays() {
        let dir = tempfile::tempdir().unwrap();
        let node = dir.path().join("0badcafe");
        let holds = node.join(node_home::names::DESCRIPTOR);
        std::fs::create_dir(&node).unwrap();
        std::fs::write(&holds, b"").unwrap();
        let (tells, mut heard) = futures::channel::mpsc::unbounded();
        let took = THIS_COMPUTER.take_off(node.clone(), Over::Nothing, tells);
        assert_eq!(futures::executor::block_on(took), Err(Why::Logged));
        assert!(heard.try_recv().is_err());
        assert!(holds.exists());
    }

    #[test]
    fn the_apps_mark_goes_with_the_node_it_was_set_for() {
        let dir = tempfile::tempdir().unwrap();
        let node = dir.path().join("0badcafe");
        std::fs::create_dir(&node).unwrap();
        std::fs::write(node.join("key-untold"), b"").unwrap();
        assert_eq!(emptied(&node), Ok(Ended::Done));
        assert!(!node.exists());
    }
}
