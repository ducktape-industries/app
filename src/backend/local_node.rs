//! The ducktape nodes the app runs on this computer, each in a workspace (`nodes/<id>` under the ducktape home, `local`
//! founded before, or a link there to a folder its person started a node in and had the app take over); and the nodes it
//! does not run. A node's release, start, keeper, stop and list are core's own, `node_home`, which does them for whoever
//! asks: this file asks it, and says in a person's words what it answered.
use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use abi::carrier::valset::Grant;
use commonware_cryptography::{Signer as _, ed25519};
use ducktape_host::contract::{
    Apart, ConfirmInvite, Door, Fetched, Kept, LocalNode, NodeEnd, Release, Stands, Started,
};
use ducktape_host::locale::Phrase;
use ducktape_host::teardown::Found;
use ducktape_updater::TrustedKeys;
use node_home::lifetime::{self, Ended, Running};
use node_home::nodes::{self, Node, Unread};
use node_home::release::{Channel, Placed, Refused};
use node_home::removal;
use node_home::{End, Keeping, NodeEnded, Phase, Workspace};
use node_seal::reach::Pass;
use noded_client::endpoint::local_url;
use noded_client::hex::hex_encode;
use noded_client::ways;
use noded_client::words::{failed_at, failed_for, own};
use view_wire::methods::refusal;

use super::{RpcClient, no_home};

const KEY_UNTOLD: &str = "key-untold";
const HOUR_MS: u64 = 60 * 60 * 1000;
const NO_FOLDER: Phrase = crate::sentences::there_is_no_such_folder;
const RUNS_NONE: Phrase = crate::sentences::only_machine_running_this_node;
const VOTES_NOT: Phrase = crate::sentences::this_computer_does_not_keep;
const HAS_A_NODE_RELEASE: bool = cfg!(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
));

/// This computer's nodes, as an app that was itself released runs them.
struct Released;

static RELEASED: Option<Released> = match HAS_A_NODE_RELEASE && crate::update::PUBLISHED {
    true => Some(Released),
    false => None,
};

pub(crate) fn on_this_computer() -> Option<&'static dyn LocalNode> {
    RELEASED.as_ref().map(|released| released as &dyn LocalNode)
}

impl LocalNode for Released {
    fn workspace(&self) -> rt::Fut<'static, Result<PathBuf, Phrase>> {
        Box::pin(looking(waiting_in))
    }

    fn workspaces(&self) -> rt::Fut<'static, Result<Vec<Kept>, Phrase>> {
        Box::pin(looking(|ducktape_home| {
            Ok(held_in(ducktape_home)?.into_iter().map(kept).collect())
        }))
    }

    fn apart(&self) -> rt::Fut<'static, Vec<Result<Apart, Phrase>>> {
        Box::pin(async move {
            let looked =
                looking(|ducktape_home| Ok(apart_among(ducktape_home, nodes::here(ducktape_home))));
            looked.await.unwrap_or_else(|why| vec![Err(why)])
        })
    }

    fn take_over(
        &self,
        workspace: PathBuf,
        fetching: Fetched,
    ) -> rt::Fut<'static, Result<Release, Phrase>> {
        let renewing = self.renew(workspace.clone(), fetching);
        Box::pin(async move {
            let release = renewing.await?;
            looking(move |ducktape_home| {
                keep_its_address(&workspace)?;
                link(ducktape_home, &workspace)
            })
            .await?;
            Ok(release)
        })
    }

    fn fetch(
        &self,
        workspace: PathBuf,
        fetching: Fetched,
    ) -> rt::Fut<'static, Result<Release, Phrase>> {
        Box::pin(async move {
            let (channel, folder) = (channel(), Workspace::at(workspace).programs_dir());
            let release = channel.newest().await.map_err(unplaced)?;
            let placed = release.place_anew(&folder, in_percent(fetching)).await;
            Ok(released(placed.map_err(unplaced)?))
        })
    }

    fn give_each_its_own(&self) -> rt::Fut<'static, Result<Vec<PathBuf>, Phrase>> {
        Box::pin(async move {
            let without = looking(|ducktape_home| {
                let mut workspaces = workspaces_in(ducktape_home)?;
                workspaces.retain(|workspace| Workspace::at(workspace).own_program().is_none());
                Ok(workspaces)
            });
            let without = without.await?;
            if without.is_empty() {
                return Ok(without);
            }
            let channel = channel();
            let release = channel.newest().await.map_err(unplaced)?;
            for workspace in &without {
                let folder = Workspace::at(workspace).programs_dir();
                let placed = release.place(&folder, |_, _| {}).await;
                placed.map_err(unplaced)?;
            }
            Ok(without)
        })
    }

    fn renew(
        &self,
        workspace: PathBuf,
        fetching: Fetched,
    ) -> rt::Fut<'static, Result<Release, Phrase>> {
        Box::pin(async move {
            let (channel, node) = (channel(), Workspace::at(workspace));
            let renewed = lifetime::renew(&node, &channel, in_percent(fetching)).await;
            let placed = renewed.map_err(unplaced)?;
            Ok(placed.map_or(Release::Held, released))
        })
    }

    fn start(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Started, Phrase>> {
        Box::pin(started_by(workspace, lifetime::start))
    }

    fn start_anew(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Started, Phrase>> {
        Box::pin(started_by(workspace, lifetime::start_anew))
    }

    fn serves(&self, workspace: PathBuf, address: String) -> rt::Fut<'static, Option<String>> {
        Box::pin(async move {
            let asked = ducktape_host::backend::address_client(address.clone());
            let said = asked.access(None).await.ok();
            let serves = in_the_workspace(workspace, move |node| Ok(serving(node, address, said)));
            serves.await.ok().flatten()
        })
    }

    fn watch(&self, workspace: PathBuf) -> rt::Fut<'static, Result<NodeEnd, Phrase>> {
        Box::pin(in_the_workspace(workspace, |node| {
            lifetime::watch(node)
                .map(ended_as)
                .map_err(|why| phrase!(how_node_ended_could_not, why = own(why)))
        }))
    }

    fn stop(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(in_the_workspace(workspace, |node| {
            lifetime::stop(node).map(drop).map_err(not_stopped)
        }))
    }

    fn keep_key_untold(
        &self,
        workspace: PathBuf,
        untold: bool,
    ) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(in_the_workspace(workspace, move |node| {
            keep_untold(node.dir(), untold)
        }))
    }

    fn node_key(&self, workspace: &Path) -> PathBuf {
        Workspace::at(workspace).identity_path()
    }

    fn door(&self, address: String, settled: bool) -> rt::Fut<'static, Option<Door>> {
        Box::pin(async move {
            let node = ducktape_host::backend::address_client(address);
            Door::said(node.halo_door(settled).await.ok()??)
        })
    }
}

/// Runs `look` over the ducktape home off the threads that serve.
async fn looking<T: Send + 'static>(
    look: impl FnOnce(&Path) -> Result<T, Phrase> + Send + 'static,
) -> Result<T, Phrase> {
    let looked = rt::task::blocking(move || look(&ducktape_home::root().map_err(no_home)?));
    looked
        .await
        .unwrap_or(Err(phrase!(reading_this_computers_nodes_did)))
}

/// Runs `work` on the node in `workspace` off the threads that serve: it waits for that node, or for the disk.
async fn in_the_workspace<T: Send + 'static>(
    workspace: PathBuf,
    work: impl FnOnce(&Workspace) -> Result<T, Phrase> + Send + 'static,
) -> Result<T, Phrase> {
    let named = workspace.display().to_string();
    let worked = rt::task::blocking(move || work(&Workspace::at(workspace)));
    worked
        .await
        .unwrap_or_else(|_| Err(phrase!(what_was_asked_of_node, named)))
}

/// Has `start` start the node in a workspace that is there, on `~/.local/bin/ducktape` where the workspace has none.
async fn started_by(
    workspace: PathBuf,
    start: fn(&Workspace, &Path) -> Result<Running, String>,
) -> Result<Started, Phrase> {
    let shared = home()?.join(".local").join("bin").join("ducktape");
    in_the_workspace(workspace, move |node| {
        let is_there = exists(node.dir())?;
        if !is_there {
            return Err(failed_for(node.dir().display(), &NO_FOLDER));
        }
        start(node, &shared)
            .map(|running| started(node, running))
            .map_err(|why| phrase!(node_did_not_start_why, why = own(why)))
    })
    .await
}

fn not_stopped(why: String) -> Phrase {
    phrase!(node_was_not_stopped_why, why = own(why))
}

fn exists(workspace: &Path) -> Result<bool, Phrase> {
    let is_there = workspace.try_exists();
    is_there.map_err(|error| failed_at(workspace.display(), error))
}

/// Where core's stable releases are, by the key that signs them as of this app's own release.
fn channel() -> Channel {
    let signer = TrustedKeys::published().signer_at(crate::update::own_sequence());
    Channel::new(publisher::NODE_RELEASE, &signer.to_string())
}

fn released(placed: Placed) -> Release {
    match placed {
        Placed::Now => Release::Placed,
        Placed::Before | Placed::Newer => Release::Held,
    }
}

fn unplaced(refusal: Refused) -> Phrase {
    match refusal {
        Refused::Unnamed {
            url,
            program,
            platform,
        } => phrase!(no_program_for_this_platform, url, program, platform),
        Refused::Another { url, got, named } => phrase!(another_file_than_signed, url, got, named),
        Refused::Unreached { url, said } => phrase!(could_not_be_fetched, url, said),
        Refused::Unsigned { url, said } => phrase!(does_not_read_as_a_release, url, said),
        Refused::Home(error) => phrase!(ducktape_could_not_be_placed, error),
    }
}

/// Tells `fetching` each percent of a program's published length as it comes in.
fn in_percent(fetching: Fetched) -> impl FnMut(u64, Option<u64>) + Send {
    let mut told = None;
    move |held, length| {
        let Some(length) = length.filter(|length| *length > 0) else {
            return;
        };
        let percent = (held.saturating_mul(100) / length).min(100) as u8;
        if told != Some(percent) {
            told = Some(percent);
            fetching(percent);
        }
    }
}

fn started(node: &Workspace, running: Running) -> Started {
    Started {
        address: told(node, running.address),
        setup_code: running.setup_code,
        workspace: running.workspace,
        pid: running.pid,
        started: running.started,
    }
}

fn ended_as(ended: Ended) -> NodeEnd {
    match ended.node {
        NodeEnded::Asked => NodeEnd::Asked,
        NodeEnded::Crashed => NodeEnd::Crashed,
        NodeEnded::Failed(said) => NodeEnd::Failed {
            said,
            log: ended.log,
        },
        NodeEnded::Outdated(version) => NodeEnd::Outdated { version },
    }
}

/// Each of `here`, the nodes on this computer, that the app does not run and could: one of a network, whose key and
/// address are in its own workspace. A service left for a folder that is gone keeps no node.
fn apart_among(
    ducktape_home: &Path,
    here: Vec<Result<Node, Unread>>,
) -> Vec<Result<Apart, Phrase>> {
    let made = match workspaces_in(ducktape_home) {
        Ok(made) => made,
        Err(why) => return vec![Err(why)],
    };
    let made: BTreeSet<PathBuf> = made.iter().map(|made| real(made)).collect();
    let is_the_apps = |workspace: &Path| made.contains(&real(workspace));
    let read = here.into_iter().filter_map(|node| match node {
        Ok(node) if is_the_apps(&node.workspace) => None,
        Ok(node) => {
            tell_of(&node);
            apart(node).map(Ok)
        }
        Err(Unread { workspace, why }) => {
            let is_said = workspace == ducktape_home || workspace.exists();
            let is_said = is_said && !is_the_apps(&workspace);
            is_said.then(|| Err(failed_at(workspace.display(), why)))
        }
    });
    read.collect()
}

/// Tells the clients of `node` where it answers, while it runs.
fn tell_of(node: &Node) {
    if let (nodes::Stands::Runs(_), Some(at)) = (&node.stands, node.address) {
        let workspace = Workspace::at(&node.workspace);
        let keys = node.keys.as_ref().unwrap_or(&node.workspace);
        told(&workspace.node_keys_in(keys), at);
    }
}

/// Tells the clients of the node in the workspace that it answers at `at`, whatever address they know it by: the URL
/// they reach it at there.
fn told(node: &Workspace, at: SocketAddr) -> String {
    let address = local_url(at);
    match node.identity() {
        Ok(key) => ways::answers_at(key_of(&key), address.clone()),
        Err(error) => {
            let workspace = node.dir().display();
            tracing::debug!(target: "ducktape::app", %workspace, %error, "a node's key not read");
        }
    }
    address
}

fn key_of(key: &ed25519::PrivateKey) -> [u8; 32] {
    let public = key.public_key();
    (public.as_ref().try_into()).expect("an ed25519 key is 32 bytes")
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn apart(node: Node) -> Option<Apart> {
    let holds_its_key =
        node.keys.is_none() && Workspace::at(&node.workspace).identity_path().exists();
    if !holds_its_key {
        return None;
    }
    let stands = match node.stands {
        nodes::Stands::Runs(_) => Stands::Runs,
        nodes::Stands::Starts => Stands::Starts,
        nodes::Stands::Down(record) => Stands::Down {
            said: ended_on(record.and_then(|record| record.end)),
            log: Some(node.log).filter(|log| log.exists()),
        },
    };
    Some(Apart {
        workspace: node.workspace,
        network: node.network?,
        at: node.address?,
        stands,
    })
}

fn ended_on(end: Option<End>) -> Option<Phrase> {
    match end {
        Some(End::Asked) => None,
        Some(End::Failed { said } | End::Lost { said }) => Some(own(said)),
        Some(End::Outdated { version }) => Some(phrase!(its_network_moved_to_protocol, version)),
        Some(End::Unknown) | None => Some(phrase!(it_ended_without_saying_why)),
    }
}

/// Has the node in `workspace` answer from its next start where it last did.
fn keep_its_address(workspace: &Path) -> Result<(), Phrase> {
    let node = Workspace::at(workspace);
    let Ok(answered) = node.http() else {
        return Ok(());
    };
    let kept = node.keep_http(answered);
    kept.map_err(|error| failed_at(workspace.display(), error))
}

/// Lists the folder `workspace`, left where it is, among those whose nodes the app runs.
fn link(ducktape_home: &Path, workspace: &Path) -> Result<(), Phrase> {
    let is_linked = !links_to(ducktape_home, workspace)?.is_empty();
    if is_linked {
        return Ok(());
    }
    let nodes = ducktape_home::nodes(ducktape_home);
    let link = fresh_in(ducktape_home);
    let linked =
        std::fs::create_dir_all(&nodes).and_then(|()| std::os::unix::fs::symlink(workspace, &link));
    linked.map_err(|error| failed_at(link.display(), error))
}

fn links_to(ducktape_home: &Path, workspace: &Path) -> Result<Vec<PathBuf>, Phrase> {
    let nodes = ducktape_home::nodes(ducktape_home);
    let entries = match std::fs::read_dir(&nodes) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        read => read.map_err(|error| failed_at(nodes.display(), error))?,
    };
    let mut links = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|error| failed_at(nodes.display(), error))?
            .path();
        let leads_there = std::fs::read_link(&path).is_ok_and(|to| nodes.join(to) == workspace);
        if leads_there {
            links.push(path);
        }
    }
    Ok(links)
}

/// Whether the app made `workspace`, so it goes with its network; any other is its person's own folder.
fn is_made_in(ducktape_home: &Path, workspace: &Path) -> bool {
    let nodes = ducktape_home::nodes(ducktape_home);
    let is_local = workspace == ducktape_home::local_workspace(ducktape_home);
    is_local | (workspace.parent() == Some(nodes.as_path()))
}

pub(super) fn stays(workspace: &Path) -> bool {
    let ducktape_home = ducktape_home::root();
    !ducktape_home.is_ok_and(|ducktape_home| is_made_in(&ducktape_home, workspace))
}

/// Stops the node in `workspace`, which stays its person's own, and takes it off the list of those whose nodes the app
/// runs: whether it was on it.
pub(super) async fn let_go(workspace: PathBuf) -> Result<bool, Phrase> {
    in_the_workspace(workspace, |node| {
        lifetime::uninstall(node).map_err(not_stopped)?;
        unlinked(&ducktape_home::root().map_err(no_home)?, node.dir())
    })
    .await
}

fn unlinked(ducktape_home: &Path, workspace: &Path) -> Result<bool, Phrase> {
    let links = links_to(ducktape_home, workspace)?;
    for link in &links {
        std::fs::remove_file(link).map_err(|error| failed_at(link.display(), error))?;
    }
    Ok(!links.is_empty())
}

/// A workspace whose node the app runs, and the network it holds, or why that did not read.
pub(super) struct Held {
    pub(super) workspace: PathBuf,
    pub(super) network: Result<Option<(String, u64)>, Phrase>,
}

pub(super) async fn held() -> Result<Vec<Held>, Phrase> {
    looking(held_in).await
}

fn held_in(ducktape_home: &Path) -> Result<Vec<Held>, Phrase> {
    let workspaces = workspaces_in(ducktape_home)?.into_iter();
    let held = workspaces.map(|workspace| Held {
        network: network_of(&Workspace::at(&workspace)),
        workspace,
    });
    Ok(held.collect())
}

fn network_of(node: &Workspace) -> Result<Option<(String, u64)>, Phrase> {
    let holds_one = node.joined();
    if !holds_one {
        return Ok(None);
    }
    let holds = node.descriptor();
    let holds = holds.map_err(|error| failed_at(node.dir().display(), error))?;
    Ok(Some((holds.network, holds.time)))
}

/// The workspace that holds `network`, or every one that cannot say what it holds, each with why, where none that says
/// so does.
pub(super) fn workspace_of(workspaces: Vec<Held>, network: &(String, u64)) -> Found {
    let mut unsaid = Vec::new();
    for held in workspaces {
        match held.network {
            Ok(Some(of)) if of == *network => return Found::Here(held.workspace),
            Ok(_) => {}
            Err(why) => unsaid.push((held.workspace, why)),
        }
    }
    match unsaid.is_empty() {
        true => Found::Nowhere,
        false => Found::Unsaid(unsaid),
    }
}

fn identity(node: &Workspace) -> Result<ed25519::PrivateKey, Phrase> {
    let key = node.identity();
    key.map_err(|error| failed_at(node.dir().display(), error))
}

fn unsigned(code: &'static str) -> impl Fn(Phrase) -> view_wire::Error {
    move |said| view_wire::Error::new(code, said.said(crate::os::tongue()).to_string())
}

/// An invite to `network`, which `client` reads, signed by the validator node this computer runs of it.
pub(super) async fn invite(
    client: &RpcClient,
    network: &(String, u64),
    confirm: ConfirmInvite,
) -> Result<String, view_wire::Error> {
    let held = held().await.map_err(unsigned(refusal::HOST_FAULT))?;
    signed(held, client, network, confirm).await
}

async fn signed(
    held: Vec<Held>,
    client: &RpcClient,
    network: &(String, u64),
    confirm: ConfirmInvite,
) -> Result<String, view_wire::Error> {
    let makes_none = unsigned(refusal::INVITE_UNSUPPORTED);
    let failed = unsigned(refusal::HOST_FAULT);
    let here = match workspace_of(held, network) {
        Found::Here(workspace) => workspace,
        Found::Nowhere => return Err(makes_none(RUNS_NONE)),
        Found::Unsaid(unsaid) => {
            let each = unsaid
                .iter()
                .map(|(workspace, why)| phrase!(node_in_at_may_be, at = workspace.display(), why));
            return Err(failed(Phrase::joined(each, "\n")));
        }
    };
    let key = in_the_workspace(here, identity).await.map_err(&failed)?;
    let (network, _) = network;
    let votes = noded_client::identity::validates(client, network, &key).await;
    let votes = votes.map_err(unsigned(refusal::NODE_FAILED))?;
    if !votes {
        return Err(makes_none(VOTES_NOT));
    }
    let days = confirm(key_of(&key)).await?;
    let since = rt::time::SystemTime::now().duration_since(rt::time::UNIX_EPOCH);
    let since =
        since.map_err(|error| failed(phrase!(this_computers_clock_does_not, why = own(error))))?;
    let now = since.as_millis() as u64;
    let grant = Grant {
        network: network.clone().into_bytes(),
        nonce: rand::random(),
        expires: now.saturating_add(days.saturating_mul(24 * HOUR_MS)),
    };
    Ok(hex_encode(&abi::encode(&node_home::invite(&key, grant))))
}

fn kept(held: Held) -> Kept {
    let Held { workspace, network } = held;
    let node = Workspace::at(&workspace);
    Kept {
        stopped: node.stays_stopped(),
        answers: answers(&node).map(|at| told(&node, at)),
        key_untold: workspace.join(KEY_UNTOLD).exists(),
        network,
        workspace,
    }
}

/// Where the node in the workspace answers, while it serves.
fn answers(node: &Workspace) -> Option<SocketAddr> {
    let Ok(Keeping::Kept(Some(record))) = node.keeping() else {
        return None;
    };
    let serves = record.phase == Phase::Serving && !record.is_over();
    serves.then(|| node.http().ok()).flatten()
}

/// Where the node in the workspace serves, now that `said` was answered at `address`: there, where the node signed it,
/// else where its record says. Another program may have that port, and nodes signed nothing before core's change 1059.
fn serving(node: &Workspace, address: String, said: Option<String>) -> Option<String> {
    let signed = said.and_then(|said| Pass::read(&said).ok());
    let signer = signed.map(|pass| pass.signed.access.node);
    let its_key = node.identity().ok().map(|key| key_of(&key));
    let is_the_nodes = signer.is_some() && signer == its_key;
    match is_the_nodes {
        true => Some(address),
        false => answers(node).map(|at| told(node, at)),
    }
}

fn home() -> Result<PathBuf, Phrase> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    home.map(PathBuf::from)
        .ok_or(phrase!(ducktape_goes_under_home_which))
}

/// The workspaces of the nodes the app runs. A folder a node was taken out of is none, whatever its person keeps there.
fn workspaces_in(ducktape_home: &Path) -> Result<Vec<PathBuf>, Phrase> {
    let made = ducktape_home::made_workspaces(ducktape_home);
    let mut made =
        made.map_err(|error| failed_at(ducktape_home::nodes(ducktape_home).display(), error))?;
    made.retain(|workspace| is_written_in(workspace));
    Ok(made)
}

/// Whether anything a node or a halo wrote in `workspace` is there, or may be, where that does not read.
pub(super) fn is_written_in(workspace: &Path) -> bool {
    let entries = match std::fs::read_dir(workspace) {
        Err(error) => return error.kind() != std::io::ErrorKind::NotFound,
        Ok(entries) => entries,
    };
    let halo = Workspace::at(workspace).halo();
    entries.flatten().any(|entry| {
        let is_the_halos = entry.path() == halo.dir();
        match is_the_halos {
            true => is_written_in(halo.dir()),
            false => (entry.file_name().to_str()).is_some_and(removal::is_a_nodes),
        }
    })
}

/// The workspace of a node of no network yet that the app made, or a new one where none waits for its network.
fn waiting_in(ducktape_home: &Path) -> Result<PathBuf, Phrase> {
    let mut held = held_in(ducktape_home)?;
    held.retain(|held| is_made_in(ducktape_home, &held.workspace));
    let waiting = held.into_iter().find(|held| held.network == Ok(None));
    Ok(waiting.map_or_else(|| fresh_in(ducktape_home), |held| held.workspace))
}

/// What the app wrote in a workspace it made, taken out of it.
pub(super) fn unmarked(workspace: &Path) -> Result<(), Phrase> {
    keep_untold(workspace, false)
}

fn keep_untold(workspace: &Path, untold: bool) -> Result<(), Phrase> {
    let mark = workspace.join(KEY_UNTOLD);
    let kept = match untold {
        true => std::fs::write(&mark, b""),
        false => match std::fs::remove_file(&mark) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        },
    };
    kept.map_err(|error| failed_at(mark.display(), error))
}

fn fresh_in(ducktape_home: &Path) -> PathBuf {
    ducktape_home::nodes(ducktape_home).join(format!("{:08x}", rand::random::<u32>()))
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::sync::Arc;

    use super::*;

    #[test]
    fn each_channels_app_is_built_to_found_networks_here_and_published_on_its_channel() {
        let releases = [
            (
                "stable",
                include_str!("../../.forge/workflows/release-stable.toml"),
            ),
            (
                "development",
                include_str!("../../.forge/workflows/release-development.toml"),
            ),
        ];
        for (channel, workflow) in releases {
            let jobs = jobs_of(workflow);
            for id in ["linux", "macos"] {
                assert_eq!(stamped(&jobs, id), Some(channel), "release-{channel} {id}");
            }
            let publish = job(&jobs, "publish");
            assert_eq!(publish["env"]["CHANNEL"].as_str(), Some(channel));
        }
    }

    #[test]
    fn the_node_is_taken_from_the_one_folder_the_mirror_publishes_it_in() {
        let mirror = include_str!("../../ops/signer/ducktape-mirror.sh");
        let folders: Vec<_> = mirror
            .lines()
            .filter_map(|line| line.trim_start().split_once("folder=")?.1.split(' ').next())
            .collect();
        let taken_from = publisher::NODE_RELEASE.rsplit('/').next().unwrap();
        assert_eq!(folders, [taken_from]);
    }

    fn jobs_of(workflow: &str) -> Vec<toml::Value> {
        let workflow: toml::Table = workflow.parse().unwrap();
        workflow["jobs"].as_array().unwrap().clone()
    }

    fn job<'a>(jobs: &'a [toml::Value], id: &str) -> &'a toml::Value {
        let found = jobs.iter().find(|job| job["id"].as_str() == Some(id));
        found.unwrap_or_else(|| panic!("no {id} job"))
    }

    fn stamped<'a>(jobs: &'a [toml::Value], id: &str) -> Option<&'a str> {
        job(jobs, id).get("env")?.get("DUCKTAPE_CHANNEL")?.as_str()
    }

    const REFUSES: &str = "the protocol trust record could not be read or installed";
    const AT: &str = "127.0.0.1:62409";

    fn home_net() -> (String, u64) {
        ("home-net".to_owned(), 7)
    }

    /// A node of `home-net` in `workspace` that last answered at `AT`.
    fn a_node_in(workspace: &Path) -> Workspace {
        std::fs::create_dir_all(workspace).unwrap();
        std::fs::write(workspace.join("identity.key"), b"").unwrap();
        let node = Workspace::at(workspace);
        node.write_http(AT.parse().unwrap()).unwrap();
        let (network, time) = home_net();
        let descriptor = node_home::Descriptor {
            network,
            time,
            block_time_ms: 1000,
        };
        let unanchored = None::<&node_home::Descriptor>;
        node.mark_founded(&descriptor, unanchored).unwrap();
        node
    }

    /// A node of `home-net` in `workspace`, as core lists it once it failed there.
    fn failed_in(workspace: &Path) -> Node {
        let hold = a_node_in(workspace).hold(node_home::Holder::Run).unwrap();
        let said = REFUSES.to_owned();
        hold.ended(End::Failed { said }).unwrap();
        drop(hold);
        let Keeping::Free(record) = Workspace::at(workspace).keeping().unwrap() else {
            panic!("nothing keeps it");
        };
        listed(workspace, AT.parse().unwrap(), nodes::Stands::Down(record))
    }

    fn listed(workspace: &Path, at: SocketAddr, stands: nodes::Stands) -> Node {
        Node {
            workspace: workspace.to_path_buf(),
            keys: None,
            network: Some(home_net()),
            address: Some(at),
            stands,
            stays_stopped: false,
            service: None,
            program: None,
            log: workspace.join(node_home::service::LOG),
        }
    }

    fn down_in(workspace: &Path) -> Apart {
        Apart {
            workspace: workspace.to_path_buf(),
            network: home_net(),
            at: AT.parse().unwrap(),
            stands: Stands::Down {
                said: Some(Phrase::as_is(REFUSES)),
                log: None,
            },
        }
    }

    #[test]
    fn a_node_the_app_could_run_and_does_not_is_told_with_its_last_error_and_its_log() {
        let folder = tempfile::tempdir().unwrap();
        let (home, elsewhere) = (folder.path().join("home"), folder.path().join("pond"));
        let made = failed_in(&ducktape_home::nodes(&home).join("a"));
        let here = [failed_in(&home), made, failed_in(&elsewhere)];
        let told = |here: &[Node]| {
            let here = here.iter().cloned().map(Ok).collect();
            apart_among(&home, here)
        };
        assert_eq!(told(&here), [Ok(down_in(&home)), Ok(down_in(&elsewhere))]);
        std::fs::write(home.join(node_home::service::LOG), b"").unwrap();
        let log = Some(home.join(node_home::service::LOG));
        let [Ok(found)] = &told(&here[..1])[..] else {
            panic!("the home's node alone")
        };
        assert!(matches!(&found.stands, Stands::Down { log: read, .. } if *read == log));

        let its_own = || failed_in(&elsewhere);
        let not_ones_to_run = [
            Node {
                keys: Some(folder.path().join("keys")),
                ..its_own()
            },
            Node {
                network: None,
                ..its_own()
            },
            Node {
                address: None,
                ..its_own()
            },
        ];
        assert_eq!(told(&not_ones_to_run), []);
        let keyless = its_own();
        std::fs::remove_file(elsewhere.join("identity.key")).unwrap();
        assert_eq!(told(&[keyless]), []);
    }

    #[test]
    fn a_node_that_does_not_read_is_told_as_why_unless_its_folder_is_gone_or_the_apps() {
        let folder = tempfile::tempdir().unwrap();
        let (home, elsewhere) = (folder.path().join("home"), folder.path().join("pond"));
        std::fs::create_dir(&elsewhere).unwrap();
        let made = ducktape_home::nodes(&home).join("a");
        let told = |workspace: &Path| {
            let (workspace, why) = (workspace.to_path_buf(), "denied".to_owned());
            apart_among(&home, vec![Err(Unread { workspace, why })])
        };
        for workspace in [&home, &elsewhere] {
            let why = failed_at(workspace.display(), "denied");
            assert_eq!(told(workspace), [Err(why)]);
        }
        assert_eq!(told(&folder.path().join("gone")), []);
        std::fs::create_dir_all(Workspace::at(&made).programs_dir()).unwrap();
        assert_eq!(told(&made), []);
    }

    #[test]
    fn a_node_taken_over_starts_where_it_last_answered_whatever_its_settings_name() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path();
        let node = a_node_in(home);
        let kept = || node.settings().unwrap().http.map(node_home::Place::at);
        let named = Some("127.0.0.1:8545".parse().unwrap());
        std::fs::write(node.settings_file(), "http = \"127.0.0.1:8545\"\n").unwrap();
        assert_eq!(kept(), named);
        keep_its_address(home).unwrap();
        assert_eq!(kept(), Some(AT.parse().unwrap()));
        std::fs::remove_file(home.join("http")).unwrap();
        std::fs::write(node.settings_file(), "http = \"127.0.0.1:8545\"\n").unwrap();
        keep_its_address(home).unwrap();
        assert_eq!(kept(), named, "it never answered elsewhere");
    }

    #[test]
    fn a_node_taken_over_is_the_apps_in_the_folder_it_has_until_let_go() {
        let folder = tempfile::tempdir().unwrap();
        let (home, elsewhere) = (folder.path().join("home"), folder.path().join("pond"));
        let nodes = [failed_in(&home), failed_in(&elsewhere)];
        for workspace in [&home, &elsewhere] {
            for _ in 0..2 {
                link(&home, workspace).unwrap();
            }
            assert!(!is_made_in(&home, workspace));
        }
        let told = || apart_among(&home, nodes.iter().cloned().map(Ok).collect());
        assert_eq!(told(), []);
        let mut run = workspaces_in(&home).unwrap();
        run.sort();
        assert_eq!(run, [home.clone(), elsewhere.clone()]);
        assert_eq!(unlinked(&home, &home), Ok(true));
        assert_eq!(unlinked(&home, &home), Ok(false));
        assert_eq!(workspaces_in(&home), Ok(vec![elsewhere.clone()]));
        assert_eq!(told(), [Ok(down_in(&home))]);
        let made = ducktape_home::nodes(&home).join("a");
        assert!(is_made_in(&home, &made));
        assert!(is_made_in(&home, &ducktape_home::local_workspace(&home)));
    }

    #[test]
    fn a_folder_its_node_was_taken_out_of_is_no_workspace_whatever_its_person_keeps_there() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path();
        let made = |name: &str| {
            let node = a_node_in(&ducktape_home::nodes(home).join(name));
            let theirs = node.halo().dir().join("outside").join("pond.jpg");
            std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
            std::fs::write(&theirs, b"duck").unwrap();
            std::fs::write(node.halo().dir().join("identity.key"), b"").unwrap();
            (node.dir().to_path_buf(), theirs)
        };
        let ((emptied, theirs), (beside, _)) = (made("a"), made("b"));
        assert_eq!(
            workspaces_in(home),
            Ok(vec![emptied.clone(), beside.clone()])
        );
        removal::emptied(&emptied).unwrap();
        assert_eq!(std::fs::read(&theirs).unwrap(), b"duck");
        assert_eq!(workspaces_in(home), Ok(vec![beside]));
        let given = waiting_in(home).unwrap();
        assert!(!given.exists(), "{given:?} was given to a founding");
        let fetched = ducktape_home::nodes(home).join("c");
        std::fs::create_dir_all(Workspace::at(&fetched).programs_dir()).unwrap();
        assert_eq!(waiting_in(home), Ok(fetched));
    }

    #[test]
    fn a_workspace_says_its_persons_stop_and_what_its_key_is_owed_until_each_is_taken_away() {
        let ducktape_home = tempfile::tempdir().unwrap();
        let workspace = ducktape_home.path().to_path_buf();
        let node = Workspace::at(&workspace);
        let said = || {
            let network = Ok(Some(home_net()));
            let kept = kept(Held {
                workspace: workspace.clone(),
                network,
            });
            (kept.stopped, kept.key_untold)
        };
        assert_eq!(said(), (false, false));
        node.keep_stopped(true).unwrap();
        assert_eq!(said(), (true, false));
        keep_untold(&workspace, true).unwrap();
        assert_eq!(said(), (true, true));
        node.keep_stopped(false).unwrap();
        assert_eq!(said(), (false, true));
        for _ in 0..2 {
            keep_untold(&workspace, false).unwrap();
        }
        assert_eq!(said(), (false, false));
    }

    #[test]
    fn a_node_says_where_it_answers_only_while_it_serves_whoever_keeps_it() {
        let folder = tempfile::tempdir().unwrap();
        let node = a_node_in(folder.path());
        assert_eq!(answers(&node), None);
        let hold = node.hold(node_home::Holder::Run).unwrap();
        assert_eq!(answers(&node), None);
        hold.serving().unwrap();
        assert_eq!(answers(&node), Some(AT.parse().unwrap()));
        hold.ended(End::Asked).unwrap();
        assert_eq!(answers(&node), None);
        drop(hold);
        assert_eq!(answers(&node), None);
    }

    struct Unopened;

    impl ways::Opener for Unopened {
        fn open(&self) -> ways::Opened {
            Box::pin(async { Err(std::io::Error::other("no stream opens")) })
        }

        fn links(&self, _: bool) -> ways::Links {
            Box::pin(std::future::pending())
        }
    }

    /// The address of what answers every request with `status` and `body`.
    fn answering(status: &'static str, body: Vec<u8>) -> SocketAddr {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let length = body.len();
            let head = format!(
                "HTTP/1.1 {status}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n"
            );
            let answer = [head.as_bytes(), &body].concat();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 1024]);
                let _ = stream.write_all(&answer);
            }
        });
        at
    }

    fn word_of(key: &ed25519::PrivateKey) -> String {
        let access = node_seal::reach::Access {
            node: key_of(key),
            chain: "home-net".to_owned(),
            coordinators: Vec::new(),
            sequence: 0,
        };
        let signed = access.sign(key);
        Pass {
            signed,
            invite: None,
        }
        .write()
    }

    #[tokio::test]
    async fn a_node_asked_before_it_serves_is_heard_as_it_answers_and_nothing_else_is_taken_for_it()
    {
        let folder = tempfile::tempdir().unwrap();
        let node = a_node_in(folder.path());
        std::fs::write(node.identity_path(), hex_encode(&[0x76; 32])).unwrap();
        let hold = node.hold(node_home::Holder::Run).unwrap();
        let asked = |at: SocketAddr| Released.serves(folder.path().to_path_buf(), local_url(at));

        let bound = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = bound.local_addr().unwrap();
        let mut waits = asked(at);
        let (mut stream, asked_already) = tokio::select! {
            answer = &mut waits => panic!("nobody answered, and it heard {answer:?}"),
            taken = async {
                use tokio::io::AsyncReadExt as _;
                let (mut stream, _) = bound.accept().await.unwrap();
                let mut request = [0; 1024];
                let read = stream.read(&mut request).await.unwrap();
                (stream, String::from_utf8_lossy(&request[..read]).into_owned())
            } => taken,
        };
        assert!(
            asked_already.starts_with("GET /v1/access "),
            "{asked_already}"
        );
        let word = word_of(&node.identity().unwrap());
        let length = word.len();
        let answer = format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\n\r\n{word}");
        tokio::io::AsyncWriteExt::write_all(&mut stream, answer.as_bytes())
            .await
            .unwrap();
        assert_eq!(waits.await, Some(local_url(at)));

        use commonware_cryptography::Signer as _;
        let another = word_of(&ed25519::PrivateKey::from_seed(7));
        let another = answering("200 OK", another.into_bytes());
        assert_eq!(asked(another).await, None);
        let says_nothing = answering("404 Not Found", b"no such path".to_vec());
        assert_eq!(asked(says_nothing).await, None);
        hold.serving().unwrap();
        let recorded = Some(local_url(AT.parse().unwrap()));
        assert_eq!(
            asked(says_nothing).await,
            recorded,
            "it says so in its record"
        );
        assert_eq!(asked(another).await, recorded);
    }

    fn status_of(node: [u8; 32]) -> Vec<u8> {
        let (network, time) = home_net();
        abi::encode(&noded_client::wire::Status {
            network,
            time,
            block_time_ms: 1000,
            epoch_length: 10,
            height: 3,
            tip: [1; 32],
            root: abi::Root([2; 32]),
            epoch: 0,
            identity: node.to_vec(),
            contract: noded_client::wire::NODE_CONTRACT,
            genesis: [3; 32],
            roles: ducktape_host::backend::test_roles(),
        })
    }

    fn runs_as_the_apps(node: &Workspace, at: SocketAddr) {
        node.write_http(at).unwrap();
        let hold = node.hold(node_home::Holder::Run).unwrap();
        hold.serving().unwrap();
        let read = kept(Held {
            workspace: node.dir().to_path_buf(),
            network: Ok(Some(home_net())),
        });
        assert_eq!(read.answers, Some(local_url(at)));
    }

    fn started_by_the_app(node: &Workspace, at: SocketAddr) {
        let running = Running {
            address: at,
            setup_code: None,
            workspace: node.dir().to_path_buf(),
            pid: 1,
            started: true,
        };
        assert_eq!(started(node, running).address, local_url(at));
    }

    fn runs_without_the_app(node: &Workspace, at: SocketAddr) {
        let read = listed(node.dir(), at, nodes::Stands::Runs(Some(1)));
        let told = apart_among(&node.dir().join("home"), vec![Ok(read)]);
        assert!(matches!(&told[..], [Ok(apart)] if apart.stands == Stands::Runs));
    }

    fn runs_on_a_key_kept_elsewhere(node: &Workspace, at: SocketAddr) {
        let keys = node.dir().join("keys");
        std::fs::create_dir(&keys).unwrap();
        std::fs::rename(node.identity_path(), keys.join("identity.key")).unwrap();
        let read = Node {
            keys: Some(keys),
            ..listed(node.dir(), at, nodes::Stands::Runs(Some(1)))
        };
        apart_among(&node.dir().join("home"), vec![Ok(read)]);
    }

    type ReadAt = fn(&Workspace, SocketAddr);

    #[tokio::test]
    async fn a_client_left_open_follows_its_node_to_another_port_while_a_program_has_its_own() {
        let reads: [(u8, ReadAt); 4] = [
            (0x71, runs_as_the_apps),
            (0x72, started_by_the_app),
            (0x73, runs_without_the_app),
            (0x74, runs_on_a_key_kept_elsewhere),
        ];
        for (seed, read) in reads {
            let folder = tempfile::tempdir().unwrap();
            let node = a_node_in(folder.path());
            std::fs::write(node.identity_path(), hex_encode(&[seed; 32])).unwrap();
            let key = key_of(&node.identity().unwrap());
            let usual = local_url(answering("404 Not Found", b"another program".to_vec()));
            ways::hold(&usual, Arc::new(Unopened), ways::At::Node(key));
            let client = RpcClient::new(usual.clone());
            assert!(client.status().await.is_err(), "{seed:x}");
            read(&node, answering("200 OK", status_of(key)));
            assert_eq!(client.status().await.unwrap().identity, key, "{seed:x}");
            ways::let_go(&usual);
        }
    }

    #[test]
    fn a_workspace_says_which_network_it_holds_whatever_its_settings_read_as() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(network_of(&Workspace::at(folder.path())), Ok(None));
        let node = a_node_in(folder.path());
        std::fs::write(node.settings_file(), "http = ").unwrap();
        assert!(node.settings().is_err());
        assert_eq!(network_of(&node), Ok(Some(home_net())));
    }

    #[test]
    fn a_download_tells_each_percent_once_and_nothing_where_its_length_is_unsaid() {
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        let heard = told.clone();
        let mut fetched = in_percent(Arc::new(move |percent| heard.lock().unwrap().push(percent)));
        for (held, length) in [
            (1, None),
            (1, Some(0)),
            (0, Some(400)),
            (3, Some(400)),
            (4, Some(400)),
            (400, Some(400)),
            (401, Some(400)),
        ] {
            fetched(held, length);
        }
        assert_eq!(*told.lock().unwrap(), [0, 1, 100]);
    }

    fn holding(at: &str, network: Result<Option<(&str, u64)>, Phrase>) -> Held {
        Held {
            workspace: PathBuf::from(at),
            network: network.map(|held| held.map(|(name, founded)| (name.to_owned(), founded))),
        }
    }

    #[test]
    fn a_network_is_in_the_one_workspace_that_holds_it_and_in_none_where_none_does() {
        let workspaces = || {
            vec![
                holding("/local", Ok(Some(("ending", 1)))),
                holding("/nodes/a", Ok(Some(("ending", 2)))),
                holding("/nodes/b", Ok(Some(("other", 2)))),
                holding("/nodes/c", Ok(None)),
            ]
        };
        let found =
            |name: &str, founded: u64| workspace_of(workspaces(), &(name.to_owned(), founded));
        assert_eq!(found("ending", 1), Found::Here(PathBuf::from("/local")));
        assert_eq!(found("ending", 2), Found::Here(PathBuf::from("/nodes/a")));
        assert_eq!(found("other", 2), Found::Here(PathBuf::from("/nodes/b")));
        assert_eq!(found("other", 1), Found::Nowhere);
    }

    #[test]
    fn a_workspace_that_cannot_say_what_it_holds_is_why_only_where_no_other_holds_the_network() {
        let network = ("ending".to_owned(), 1);
        let unread = || Phrase::as_is("its descriptor does not read");
        let silent = || holding("/nodes/a", Err(unread()));
        let holds = holding("/nodes/b", Ok(Some(("ending", 1))));
        let found = workspace_of(vec![silent(), holds], &network);
        assert_eq!(found, Found::Here(PathBuf::from("/nodes/b")));
        let unsaid = vec![(PathBuf::from("/nodes/a"), unread())];
        assert_eq!(
            workspace_of(vec![silent()], &network),
            Found::Unsaid(unsaid)
        );
    }

    #[tokio::test]
    async fn an_invite_is_unsupported_where_no_validator_runs_and_not_where_it_failed_once() {
        let folder = tempfile::tempdir().unwrap();
        let node = a_node_in(folder.path());
        let runs_it = || Held {
            workspace: folder.path().to_path_buf(),
            network: Ok(Some(home_net())),
        };
        let unread = Phrase::as_is("its descriptor does not read");
        let client = RpcClient::new("http://127.0.0.1:1");
        let code = async |held: Vec<Held>| {
            let confirm: ConfirmInvite = Box::new(|_| panic!("no validator, no card"));
            let answer = signed(held, &client, &home_net(), confirm).await;
            answer.err().map(|unsigned| unsigned.code)
        };
        let elsewhere = holding("/nodes/a", Ok(Some(("other", 7))));
        assert_eq!(
            code(vec![elsewhere]).await.as_deref(),
            Some(refusal::INVITE_UNSUPPORTED)
        );
        let silent = holding("/nodes/a", Err(unread));
        assert_eq!(
            code(vec![silent]).await.as_deref(),
            Some(refusal::HOST_FAULT)
        );
        assert_eq!(
            code(vec![runs_it()]).await.as_deref(),
            Some(refusal::HOST_FAULT),
            "it holds no key"
        );
        std::fs::write(node.identity_path(), hex_encode(&[0x75; 32])).unwrap();
        assert_eq!(
            code(vec![runs_it()]).await.as_deref(),
            Some(refusal::NODE_FAILED),
            "it is not reached"
        );
    }
}
