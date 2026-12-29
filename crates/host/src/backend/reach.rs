//! This device's reach to each node it holds access info for (`ducktape_reach`): one for the app,
//! its halo key under the app's data, each node reached by its URL with this device's proof while its
//! access info is held, and how far each has come. A test's nodes are its own thread's, as its
//! records are.

use ducktape_locale::Phrase;
use futures::StreamExt as _;
use noded_client::LaneSaid;
use noded_client::hex::hex_encode;
use noded_client::programs::{Host as _, Unanswered};
use noded_client::wire::LaneCall;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

pub use ducktape_reach::Reaching;
use ducktape_reach::{Node, Reach, Unmet};
use node_seal::reach::{Pass, Proof, VOUCHED};
use tokio::sync::watch;

use super::programs::Seat;
use super::{HeldAccess, NetworkSeat, RpcClient};
use crate::contract::LOCAL_NETWORK_ON_A_MAC;

struct Tended {
    pass: Pass,
    proof: Option<Vec<u8>>,
    reaching: watch::Receiver<Reaching>,
}

impl Tended {
    fn linked(&self) -> bool {
        *self.reaching.borrow() == Reaching::Linked
    }

    /// Its link is open, and to the very node `pass` names.
    fn linked_to(&self, pass: &Pass) -> bool {
        let (was, now) = (&self.pass.signed.access, &pass.signed.access);
        self.linked() && was.node == now.node && was.chain == now.chain
    }
}

fn reach() -> Option<&'static Reach> {
    static REACH: OnceLock<Option<Reach>> = OnceLock::new();
    let started = REACH.get_or_init(|| {
        let dirs = super::dirs();
        Reach::start(&dirs.data.join("reach"))
            .inspect_err(|error| tracing::warn!(%error, "this device's reach did not start"))
            .ok()
    });
    started.as_ref()
}

type Table = Mutex<HashMap<String, Tended>>;

#[cfg(not(any(test, feature = "test-support")))]
fn table() -> &'static Table {
    static TENDED: OnceLock<Table> = OnceLock::new();
    TENDED.get_or_init(Table::default)
}

#[cfg(any(test, feature = "test-support"))]
fn table() -> &'static Table {
    thread_local! {
        static TENDED: &'static Table = Box::leak(Box::<Table>::default());
    }
    TENDED.with(|tended| *tended)
}

fn tended() -> MutexGuard<'static, HashMap<String, Tended>> {
    table()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Reaches each node `held` names as it is held now, and lets go of every other. One linked now
/// keeps its link: an invite used up or a proof made is for the next one.
pub fn tend(held: &[HeldAccess]) {
    let mut tended = tended();
    let nothing_to_tend = held.is_empty() && tended.is_empty();
    if nothing_to_tend {
        return;
    }
    let Some(reach) = reach() else {
        return;
    };
    tended.retain(|url, _| {
        let still_held = held.iter().any(|node| node.url == *url);
        if !still_held {
            reach.release(url);
        }
        still_held
    });
    for node in held {
        if let Some(was) = tended.get_mut(&node.url) {
            let unchanged = was.pass == node.pass && was.proof == node.proof;
            if unchanged {
                continue;
            }
            if was.linked_to(&node.pass) {
                reach.learn(known(reach, &node.url, &node.pass, node.proof.as_deref()));
                was.pass = node.pass.clone();
                was.proof = node.proof.clone();
                continue;
            }
        }
        let now = Tended {
            pass: node.pass.clone(),
            proof: node.proof.clone(),
            reaching: sought(reach, &node.url, &node.pass, node.proof.as_deref()),
        };
        tended.insert(node.url.clone(), now);
    }
}

fn sought(
    reach: &Reach,
    url: &str,
    pass: &Pass,
    proof: Option<&[u8]>,
) -> watch::Receiver<Reaching> {
    reach.reach(known(reach, url, pass, proof))
}

/// The account's proof is said before the invite's: an invite pasted twice, or one used up, never
/// stands before a device whose account is there.
fn known(reach: &Reach, url: &str, pass: &Pass, proof: Option<&[u8]>) -> Node {
    let invited = pass.invited(&reach.key()).map(|proof| proof.write());
    Node {
        base: url.to_owned(),
        access: pass.signed.access.clone(),
        proofs: proof.map(Vec::from).into_iter().chain(invited).collect(),
    }
}

/// Reaches the node at `url` from the start, as each attempt does, unless its link is open: what the
/// last attempt learned may be of another network, or of a permission not given yet.
pub fn renew(url: &str) {
    let mut tended = tended();
    let Some(was) = tended.get_mut(url) else {
        return;
    };
    if was.linked() {
        return;
    }
    if let Some(reach) = reach() {
        was.reaching = sought(reach, url, &was.pass, was.proof.as_deref());
    }
}

pub fn links_may_have_ended() {
    let nothing_to_tend = tended().is_empty();
    if nothing_to_tend {
        return;
    }
    if let Some(reach) = reach() {
        reach.links_may_have_ended();
    }
}

/// How far this device has come reaching the node at `url`; none while it holds no access info.
pub fn reaching(url: &str) -> Option<watch::Receiver<Reaching>> {
    tended().get(url).map(|tended| tended.reaching.clone())
}

pub async fn lane_said_over_a_link_of_this_device(
    client: &RpcClient,
    seat: NetworkSeat,
    call: LaneCall,
) -> Option<rt::BoxStream<'static, noded_client::Result<LaneSaid>>> {
    let url = client.endpoint();
    let is_tended = tended().contains_key(url);
    let reach = is_tended.then(reach).flatten()?;
    let computer = <[u8; 32]>::try_from(call.node.as_slice()).ok()?;
    let network = Seat::new(client.clone(), &seat);
    let proving = async move {
        let is_listed = lists_the_computer(&network.ok()?, &computer).await.ok()?;
        let signer = seat.seated_signer().ok().filter(|_| is_listed)?;
        vouched(&signer, &computer).await
    };
    let mut said = reach
        .lane_said_over_its_own_link(url, call, Box::pin(proving))
        .await?;
    let said = futures::stream::poll_fn(move |cx| said.poll_recv(cx));
    Some(Box::pin(said.map(Ok)))
}

async fn lists_the_computer(network: &Seat, computer: &[u8; 32]) -> Result<bool, Unanswered> {
    const HALO: &str = "halo";
    let query = json!({"node": {"key": hex_encode(computer)}});
    let listed = network.ask(HALO, query).await?;
    Ok(!listed["node"].is_null())
}

/// The halo key of this device, which each node it reaches knows it by. None where its reach did not
/// start.
pub fn key() -> Option<[u8; 32]> {
    Some(reach()?.key())
}

/// This device's proof for `node`'s halo: `signer`, the account key seated on its network, vouching
/// for this device's halo key.
pub async fn vouched(signer: &dyn noded_client::Signer, node: &[u8; 32]) -> Option<Vec<u8>> {
    vouched_for(signer, node, &key()?).await.ok()
}

pub async fn vouched_for(
    signer: &dyn noded_client::Signer,
    node: &[u8; 32],
    halo: &[u8; 32],
) -> Result<Vec<u8>, noded_client::SignError> {
    let vouched = Proof::vouched(node, halo);
    let signature = signer.sign(VOUCHED, &vouched).await?;
    let proof = Proof::Account {
        scheme: signer.scheme(),
        key: signer.public_key(),
        signature,
    };
    Ok(proof.write())
}

/// What a person reads of `reaching`: the node's own refusal alone where one came, whichever
/// coordinator brought it; else each coordinator's step that failed, and only what that coordinator
/// said (spec page 1795990001); nothing while the node is sought or linked.
pub fn unreached(reaching: &Reaching) -> Phrase {
    match reaching {
        Reaching::Seeking | Reaching::Linked => Phrase::default(),
        Reaching::Offline => {
            let device = crate::contract::os().facts().device_noun;
            phrase!(this_device_is_offline_now, device)
        }
        Reaching::Unstarted(why) => phrase!(this_device_could_not_start, why),
        Reaching::Unmet(steps) if steps.is_empty() => phrase!(this_network_names_no_server),
        Reaching::Unmet(steps) => {
            let declined = steps.iter().find(|(_, unmet)| *unmet == Unmet::Declined);
            let telling = declined.map_or(steps.as_slice(), std::slice::from_ref);
            let said = telling.iter().map(|(at, unmet)| match unmet {
                Unmet::Unreached => phrase!(could_not_reach_at, at),
                Unmet::Unlinked => phrase!(at_answered_but_this_nodes, at),
                Unmet::Declined => phrase!(node_turned_this_device_down),
                Unmet::Undialed { inside } => {
                    phrase!(at_introduced_this_device_but, at, why = shut(*inside))
                }
            });
            Phrase::joined(said, " ")
        }
    }
}

/// What may keep a direct link shut: where an address `inside` this device's network was dialed, a permission this
/// device's system or a Mac the node is on asks its person for, else either end's network.
fn shut(inside: bool) -> Phrase {
    let facts = crate::contract::os().facts();
    let device = facts.device_noun;
    match (inside, facts.local_network_page) {
        (true, Some(page)) => phrase!(if_local_network_is_off, page),
        (true, None) => phrase!(if_node_is_on_mac, page = LOCAL_NETWORK_ON_A_MAC, device),
        (false, _) => phrase!(this_device_s_network_or, device),
    }
}
