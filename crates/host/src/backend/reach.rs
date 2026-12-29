//! This device's reach (`ducktape_reach`), one for the app, its keys under the app's data: to each network it opens by
//! its link (`by_link`), found once however many nodes of it are known here, and to each node it holds access info for,
//! by its URL with this device's proof; and how far each has come. A test's nodes are its own thread's, as its records
//! are.

use ducktape_locale::Phrase;
use futures::StreamExt as _;
use noded_client::LaneSaid;
use noded_client::hex::hex_encode;
use noded_client::programs::{Host as _, Unanswered};
use noded_client::wire::LaneCall;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use ducktape_reach::{Finding, Network, Node, Nowhere, Reach, Shown, Unmet};
pub use ducktape_reach::{Known, Reaching};
use node_seal::reach::{Pass, Proof, VOUCHED};
use tokio::sync::watch;

use super::by_link::{self, Found};
use super::programs::Seat;
use super::{HeldAccess, NetworkRecord, NetworkSeat, RpcClient};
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

struct Led {
    network: Network,
    finding: Finding,
}

/// Whether an introducer led this device's reach to a computer of the network.
fn leads(now: &watch::Receiver<Reaching>) -> bool {
    let now = now.borrow();
    matches!(*now, Reaching::Linked | Reaching::Named | Reaching::Carried)
}

/// Each node by its base, and each network opened by its link by what it is known as.
#[derive(Default)]
struct Reached {
    nodes: HashMap<String, Tended>,
    networks: HashMap<String, Led>,
    #[cfg(any(test, feature = "test-support"))]
    played: HashMap<String, watch::Sender<Reaching>>,
}

impl Reached {
    fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.networks.is_empty()
    }

    fn led_from(&self, url: &str) -> Option<(&String, &Led)> {
        let mut networks = self.networks.iter();
        networks.find(|(_, led)| led.finding.leading.leads_from(url))
    }
}

type Table = Mutex<Reached>;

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

fn tended() -> MutexGuard<'static, Reached> {
    table()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Reaches what `records` name as they stand now, and lets go of everything else.
pub fn tend(records: &[NetworkRecord]) {
    let (held, found) = (super::held_in(records), by_link::found_in(records));
    let mut tended = tended();
    let nothing_to_tend = held.is_empty() && found.is_empty() && tended.is_empty();
    if nothing_to_tend {
        return;
    }
    let Some(reach) = reach() else {
        return;
    };
    tend_nodes(reach, &mut tended.nodes, &held);
    tend_networks(reach, &mut tended.networks, found);
}

fn tend_networks(reach: &Reach, tended: &mut HashMap<String, Led>, found: Vec<Found>) {
    tended.retain(|name, _| {
        let still_found = found.iter().any(|now| now.name == *name);
        if !still_found {
            reach.lose(name);
        }
        still_found
    });
    for Found {
        name,
        network,
        bases,
    } in found
    {
        if !tended.contains_key(&name) {
            let Some(led) = led(reach, &name, network.clone()) else {
                continue;
            };
            tended.insert(name.clone(), led);
        }
        let Some(led) = tended.get_mut(&name) else {
            continue;
        };
        led.finding.leading.from(bases);
        if led.network != network {
            led.network = network.clone();
            reach.learn_of(&name, network);
        }
    }
}

fn led(reach: &Reach, name: &str, network: Network) -> Option<Led> {
    let finding = reach
        .find(name, network.clone())
        .inspect_err(|error| tracing::warn!(%error, "this device made no key to link by"))
        .ok()?;
    let (name, mut known) = (name.to_owned(), finding.known.clone());
    drop(rt::task::spawn(async move {
        while known.changed().await.is_ok() {
            let now = known.borrow_and_update().clone();
            if let Some(now) = now {
                by_link::note_found(&name, &now);
            }
        }
    }));
    Some(Led { network, finding })
}

/// One linked now keeps its link: an invite used up or a proof made is for the next one.
fn tend_nodes(reach: &Reach, tended: &mut HashMap<String, Tended>, held: &[HeldAccess]) {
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
    let Some(reach) = reach() else {
        return;
    };
    let mut tended = tended();
    let of_a_network = tended
        .led_from(url)
        .map(|(name, led)| (name.clone(), leads(&led.finding.reaching)));
    if let Some((name, leads_there)) = of_a_network {
        if !leads_there {
            find_again(reach, &mut tended.networks, &name);
        }
        return;
    }
    let node = tended.nodes.get_mut(url);
    if let Some(was) = node.filter(|was| !was.linked()) {
        was.reaching = sought(reach, url, &was.pass, was.proof.as_deref());
    }
}

fn find_again(reach: &Reach, networks: &mut HashMap<String, Led>, name: &str) {
    let Some(was) = networks.get_mut(name) else {
        return;
    };
    let Some(mut now) = led(reach, name, was.network.clone()) else {
        return;
    };
    now.finding
        .leading
        .from(was.finding.leading.bases().to_vec());
    *was = now;
}

/// Whether an introducer of `network` leads this device there: it brought it to the node at `url`, or says so as it is
/// asked now.
pub async fn is_led_to(url: &str, network: Network) -> bool {
    let goes_by_its_link = tended().led_from(url).is_some();
    let led = reaching(url).filter(|now| goes_by_its_link && leads(now));
    if led.is_some() {
        return true;
    }
    looked_up(network).await.is_some()
}

/// What an introducer of `network` says of it now, checked by what it is sought by.
pub async fn looked_up(network: Network) -> Option<Known> {
    reach()?.looked_up(network).await
}

/// The key this device links by on the network known as `name`: `another`, where an account there may not take the one
/// it has.
pub fn links_by(name: &str, another: bool) -> std::io::Result<[u8; 32]> {
    let reach = reach().ok_or(std::io::ErrorKind::NotConnected)?;
    if another {
        reach.another_key_for(name)?;
        find_again(reach, &mut tended().networks, name);
    }
    reach.key_for(name)
}

/// Notes the card this device's reach found of the network of the node at `url`: who hears how far the reach has come
/// may hear it before the card is noted.
pub fn note_its_card(url: &str) {
    let found = {
        let tended = tended();
        let led = tended.led_from(url);
        led.and_then(|(name, led)| Some((name.clone(), led.finding.known.borrow().clone()?)))
    };
    if let Some((name, known)) = found {
        by_link::note_found(&name, &known);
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

/// How far this device has come reaching the node at `url`; none while it holds nothing to reach it by.
pub fn reaching(url: &str) -> Option<watch::Receiver<Reaching>> {
    let tended = tended();
    #[cfg(any(test, feature = "test-support"))]
    if let Some(played) = tended.played.get(url) {
        return Some(played.subscribe());
    }
    let of_a_network = tended.led_from(url).map(|(_, led)| &led.finding.reaching);
    let of_a_node = tended.nodes.get(url).map(|node| &node.reaching);
    of_a_network.or(of_a_node).cloned()
}

/// This device's reach to the node at `url`, as a test moves it.
#[cfg(any(test, feature = "test-support"))]
pub fn played(url: &str) -> watch::Sender<Reaching> {
    let played = watch::Sender::new(Reaching::Seeking);
    tended().played.insert(url.to_owned(), played.clone());
    played
}

pub async fn lane_said_over_a_link_of_this_device(
    client: &RpcClient,
    seat: NetworkSeat,
    call: LaneCall,
) -> Option<rt::BoxStream<'static, noded_client::Result<LaneSaid>>> {
    let url = client.endpoint();
    let (name, knows_this_device) = {
        let tended = tended();
        let of_a_network = tended.led_from(url).filter(|(_, led)| led.network.let_in);
        match of_a_network {
            Some((name, _)) => (name.clone(), true),
            None => (
                tended.nodes.contains_key(url).then(|| url.to_owned())?,
                false,
            ),
        }
    };
    let reach = reach()?;
    let computer = <[u8; 32]>::try_from(call.node.as_slice()).ok()?;
    let network = Seat::new(client.clone(), &seat);
    let proving = async move {
        let is_listed = lists_the_computer(&network.ok()?, &computer).await.ok()?;
        if knows_this_device {
            return is_listed.then_some(Shown::Nothing);
        }
        let signer = seat.seated_signer().ok().filter(|_| is_listed)?;
        vouched(&signer, &computer).await.map(Shown::Proof)
    };
    let mut said = reach
        .lane_said_over_its_own_link(&name, call, Box::pin(proving))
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

/// What a person reads of `reaching` a node of `network`: the node's own refusal alone where one came, whichever
/// coordinator brought it; else each coordinator's step that failed, and only what that coordinator
/// said (spec page 1795990001); nothing while the node is sought or a link leads to it.
pub fn unreached(reaching: &Reaching, network: &Phrase) -> Phrase {
    match reaching {
        Reaching::Seeking | Reaching::Linked | Reaching::Named | Reaching::Carried => {
            Phrase::default()
        }
        Reaching::Offline => {
            let device = crate::contract::os().facts().device_noun;
            phrase!(this_device_is_offline_now, device)
        }
        Reaching::Nowhere(why) => nowhere(*why, network),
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

/// Why this device's reach leads to none of the computers of the network of the node at `url`; nothing where it does, or
/// may still.
pub fn why_unreached(url: &str) -> Phrase {
    let Some(reaching) = reaching(url) else {
        return Phrase::default();
    };
    let mut records = super::networks().into_iter();
    let network = records.find(|record| record.holds(url));
    let network = Phrase::as_is(network.map(|record| record.network).unwrap_or_default());
    unreached(&reaching.borrow(), &network)
}

fn nowhere(why: Nowhere, network: &Phrase) -> Phrase {
    let device = crate::contract::os().facts().device_noun;
    match why {
        Nowhere::Unasked => phrase!(couldnt_look_link_up, device),
        Nowhere::Uncarried => phrase!(server_this_link_is_looked, network),
        Nowhere::Unknown => phrase!(no_network_was_found_for),
        Nowhere::Away => phrase!(network_s_computer_is_asleep, network),
        Nowhere::Another => phrase!(other_computers_run_than_ones, network, device),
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
