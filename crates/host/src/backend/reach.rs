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
use std::collections::{HashMap, HashSet};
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
    held: HeldAccess,
    reaching: watch::Receiver<Reaching>,
}

impl Tended {
    fn linked(&self) -> bool {
        *self.reaching.borrow() == Reaching::Linked
    }

    /// Its link is open, and to the very node `pass` names.
    fn linked_to(&self, pass: &Pass) -> bool {
        let (was, now) = (&self.held.pass.signed.access, &pass.signed.access);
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

/// Whether this device's reach has a computer of the network to ask, so that nothing has to set out anew. One that is named
/// is asked so by a device no account let in yet, and turned down one that an account did.
fn leads(led: &Led) -> bool {
    match *led.finding.reaching.borrow() {
        Reaching::Linked | Reaching::Carried => true,
        Reaching::Named => !led.network.let_in,
        _ => false,
    }
}

/// Each node by its base, each network opened by its link by what it is known as, and each base a person last brought
/// an invite for.
#[derive(Default)]
struct Reached {
    nodes: HashMap<String, Tended>,
    networks: HashMap<String, Led>,
    invited: HashSet<String>,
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
    let (name, mut card) = (name.to_owned(), finding.card.clone());
    drop(rt::task::spawn(async move {
        while card.changed().await.is_ok() {
            let now = card.borrow_and_update().clone();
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
            if was.held == *node {
                continue;
            }
            if was.linked_to(&node.pass) {
                reach.learn(known(reach, node));
                was.held = node.clone();
                continue;
            }
        }
        let now = Tended {
            held: node.clone(),
            reaching: reach.reach(known(reach, node)),
        };
        tended.insert(node.url.clone(), now);
    }
}

/// The account's proof is said before the invite's: an invite pasted twice, or one used up, never
/// stands before a device whose account is there.
fn known(reach: &Reach, held: &HeldAccess) -> Node {
    let invited = held.pass.invited(&reach.key()).map(|proof| proof.write());
    Node {
        base: held.url.clone(),
        access: held.pass.signed.access.clone(),
        at: held.at.clone(),
        proofs: held.proof.clone().into_iter().chain(invited).collect(),
    }
}

/// Reaches the node at `url` from the start, as each attempt does, unless its link is open: what the
/// last attempt learned may be of another network, or of a permission not given yet.
pub fn renew(url: &str) {
    #[cfg(any(test, feature = "test-support"))]
    if tended().played.contains_key(url) {
        return;
    }
    let Some(reach) = reach() else {
        return;
    };
    let mut tended = tended();
    let of_a_network = tended
        .led_from(url)
        .map(|(name, led)| (name.clone(), leads(led)));
    if let Some((name, leads_there)) = of_a_network {
        if !leads_there {
            find_again(reach, &mut tended.networks, &name);
        }
        return;
    }
    let node = tended.nodes.get_mut(url);
    if let Some(was) = node.filter(|was| !was.linked()) {
        was.reaching = reach.reach(known(reach, &was.held));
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
        led.and_then(|(name, led)| Some((name.clone(), led.finding.card.borrow().clone()?)))
    };
    if let Some((name, card)) = found {
        by_link::note_found(&name, &card);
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

pub fn note_invited(url: &str, invited: bool) {
    let mut tended = tended();
    match invited {
        true => tended.invited.insert(url.to_owned()),
        false => tended.invited.remove(url),
    };
}

pub fn turned_down(url: &str) -> Phrase {
    let device = crate::contract::os().facts().device_noun;
    let invited = tended().invited.contains(url);
    match invited {
        true => phrase!(that_invite_did_not_let_this_device_in, device),
        false => phrase!(this_device_is_not_signed_in_there, device),
    }
}

/// What a person reads of `reaching` the node at `url` of `network`: the node's own refusal alone where one came,
/// whichever coordinator brought it; else each coordinator's step that failed, and only what that coordinator
/// said (spec page 1795990001); nothing while the node is sought or a link leads to it.
pub fn unreached(reaching: &Reaching, network: &Phrase, url: &str) -> Phrase {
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
        Reaching::Unmet(steps) if steps.is_empty() => {
            let device = crate::contract::os().facts().device_noun;
            phrase!(this_network_names_no_server, device)
        }
        Reaching::Unmet(steps) => {
            let declined = steps.iter().find(|(_, unmet)| *unmet == Unmet::Declined);
            let telling = declined.map_or(steps.as_slice(), std::slice::from_ref);
            let said = telling.iter().map(|(at, unmet)| match unmet {
                Unmet::Unreached => phrase!(could_not_reach_at, at),
                Unmet::Unlinked => phrase!(at_answered_but_this_nodes, at),
                Unmet::Declined => turned_down(url),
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
    unreached(&reaching.borrow(), &network, url)
}

fn nowhere(why: Nowhere, network: &Phrase) -> Phrase {
    let device = crate::contract::os().facts().device_noun;
    match why {
        Nowhere::NotThere => {
            let said = [phrase!(no_server_leads_to_it, network), shut(true)];
            Phrase::joined(said, " ")
        }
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
