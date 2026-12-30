//! The networks this device opens by their link, read off their records (`networks`) for its reach to find: by the link
//! itself until an account there let in the key the device links by, and from then on at every node it knows of them.
//! A link opened makes a node of the network whose URL no address answers, `https://<label>-<salt>.invalid`. A network
//! that lists no introducer is gone to at the addresses known of its `computers`, and one that lists some at where its
//! computer said it is on the internet too.

mod computers;

use abi::role::halo::Coordinator;
use ducklink::{Brings, ChainId, Computer, Lets, NetworkLink};
use ducktape_locale::Phrase;
use ducktape_reach::{Base, ItsCard, Network};
use finding::{Card, GoesBy, Known, Sought};
use identity::Op;
use node_seal::invite::Invite;
use noded_client::endpoint::UNADDRESSED;
use noded_client::hex::hex_decode;
use noded_client::identity::{Unlanded, reads_as};
use noded_client::known_by::Trust;
use noded_client::ways::At;
use noded_client::wire::Whereabouts;

use super::identity::settled_seated;
use super::known_by::{card_of, seated_of, takes};
use super::networks::{
    ByLink, NetworkRecord, NodeRecord, edit_networks, has_address, networks, on_chain,
};
use super::reach::{links_by, looked_up};
use super::{BareLink, NetworkSeat, RpcClient, ShortLink};

pub use computers::note_whereabouts;
pub(super) use computers::outside_at;

const SCHEME: &str = "https://";
/// What the key a device links by is called among the keys of its account.
const LINKS_BY: &str = "links of this device";
const HALO_LINKS_BY: &str = "links of the halo on this device";

/// A network this device's reach finds, the name it goes by there and the bases that lead to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub network: Network,
    pub bases: Vec<Base>,
}

/// What a network's introducer said of it before any of its computers was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// This device looks it up still.
    Nothing,
    /// New people come in by invite, and this device brings none and holds no account there: its computers hear nothing
    /// until the person says how they come in.
    ByInvite,
    /// Whoever opens it may ask.
    Open,
}

fn node_of(network: &ChainId) -> String {
    format!("{SCHEME}{}{UNADDRESSED}", network.authority())
}

/// The network whose link made the node at `url`.
fn opened_at(url: &str) -> Option<ChainId> {
    let named = url.strip_prefix(SCHEME)?.strip_suffix(UNADDRESSED)?;
    named.parse().ok()
}

fn id_of(record: &NetworkRecord) -> Option<ChainId> {
    let known = (record.genesis).and_then(|genesis| ChainId::of(&record.network, &genesis));
    known.or_else(|| record.nodes.iter().find_map(|node| opened_at(&node.url)))
}

fn link_of(record: &NetworkRecord) -> Option<NetworkLink> {
    NetworkLink::read(record.by_link.link.as_deref()?).ok()
}

fn brought(record: &NetworkRecord) -> Option<Brings> {
    link_of(record)?.brings
}

/// Whether nothing but the link of its network leads to `node`: it has no address, and access info leads there no more.
fn is_led_by_the_link_alone(record: &NetworkRecord, node: &NodeRecord) -> bool {
    let has_a_card = record.by_link.card.is_some();
    let lost_its_access = has_a_card && node.access.is_none() && !has_address(&node.url);
    lost_its_access || opened_at(&node.url).is_some()
}

/// The networks of `records` this device finds by their link.
pub fn found_in(records: &[NetworkRecord]) -> Vec<Found> {
    records.iter().filter_map(found).collect()
}

fn found(record: &NetworkRecord) -> Option<Found> {
    let let_in = record.by_link.let_in_by.is_some();
    let is_led = |node: &&NodeRecord| let_in || is_led_by_the_link_alone(record, node);
    let bases: Vec<Base> = (record.nodes.iter().filter(is_led))
        .map(|node| Base {
            url: node.url.clone(),
            at: address_of(record, node),
        })
        .collect();
    let (name, network) = network_of(record).filter(|_| !bases.is_empty())?;
    Some(Found {
        name,
        network,
        bases,
    })
}

/// The network of `record` as this device looks it up, and what it is known as.
fn network_of(record: &NetworkRecord) -> Option<(String, Network)> {
    let id = id_of(record)?;
    let card = card_of(record);
    let introducers = introducers_of(record, card.as_ref());
    let let_in = record.by_link.let_in_by.is_some();
    let computer = card.map(|card| card.computer);
    let introduced_to = (computer.as_ref()).filter(|_| let_in && !introducers.is_empty());
    let name = id.authority();
    let network = Network {
        sought: sought(record, link_of(record), id),
        computers: match introduced_to {
            Some(computer) => on_the_internet(record, computer).into_iter().collect(),
            None => gone_to(record, &introducers),
        },
        introducers,
        computer: computer.and_then(|computer| computer.try_into().ok()),
        let_in,
    };
    Some((name, network))
}

/// The computer of the network of `record` that let this device in, where it said it is on the internet.
fn on_the_internet(record: &NetworkRecord, computer: &[u8]) -> Option<Computer> {
    let at = outside_at(record, computer);
    (!at.is_empty()).then(|| Computer {
        key: computer.to_vec(),
        at,
    })
}

/// The computers this device goes to itself on the network of `record` before one of them let it in: where its
/// `introducers` lead there, only those its link names.
fn gone_to(record: &NetworkRecord, introducers: &[Coordinator]) -> Vec<Computer> {
    match introducers.is_empty() {
        true => computers::gone_to(record),
        false => computers::named(record),
    }
}

/// Whoever the link that opened the network of `record` names, else whom its `card` lists, which may be nobody. Before
/// it gave one, the introducer every app asks, unless the link says where its computers are.
fn introducers_of(record: &NetworkRecord, card: Option<&Card>) -> Vec<Coordinator> {
    let brought = brought(record).map(|brings| brings.introducers);
    if let Some(named) = brought.filter(|named| !named.is_empty()) {
        return named;
    }
    if let Some(card) = card {
        return card.coordinators.list.clone();
    }
    match record.by_link.computers.is_empty() {
        true => vec![default_introducer()],
        false => Vec::new(),
    }
}

/// Whether the network of `record` lists nobody who introduces a device to it. None before it gave a card.
fn lists_nobody(record: &NetworkRecord) -> Option<bool> {
    Some(card_of(record)?.coordinators.list.is_empty())
}

/// Whether a computer of `chain` gave its card here, which says whose word on where that computer is counts.
pub fn has_a_card(records: &[NetworkRecord], chain: &str) -> bool {
    let record = (records.iter()).find(|record| record.chain().as_deref() == Some(chain));
    record.is_some_and(|record| record.by_link.card.is_some())
}

/// Whether a device goes to the computers of `chain` itself, since the network lists nobody who introduces it.
fn is_gone_to_unintroduced(records: &[NetworkRecord], chain: &str) -> bool {
    let record = (records.iter()).find(|record| record.chain().as_deref() == Some(chain));
    record.and_then(lists_nobody) == Some(true)
}

fn address_of(record: &NetworkRecord, node: &NodeRecord) -> At {
    let genesis = record.genesis.filter(|_| has_address(&node.url));
    genesis.map_or(At::Nowhere, |genesis| At::Network {
        genesis,
        node: node.node,
    })
}

/// A device that holds an account there goes by the computers it knows; one that never did, by the link it was given.
fn sought(record: &NetworkRecord, link: Option<NetworkLink>, id: ChainId) -> Sought {
    let is_on_it = record.account.is_some() || record.by_link.let_in_by.is_some();
    let given = link.as_ref().map(Sought::from).filter(|_| !is_on_it);
    let known = (record.genesis.zip(seated_of(record))).map(|(genesis, seated)| {
        Sought::Known(GoesBy {
            genesis,
            set: seated.set(),
        })
    });
    let given = given.or(known);
    given
        .or(link.as_ref().map(Sought::from))
        .unwrap_or(Sought::Id(id))
}

fn default_introducer() -> Coordinator {
    let (key, at) = publisher::INTRODUCER;
    Coordinator {
        key: hex_decode(key).expect("publisher.env names a key in hex"),
        at: at.to_owned(),
    }
}

pub fn bare_link(network: &ChainId) -> Option<BareLink> {
    let link = NetworkLink {
        network: network.clone(),
        brings: None,
    };
    Some(BareLink {
        link: link.to_string(),
        node: node_of(network),
    })
}

/// Opens the network `link` names: the URL of the node of it to reach.
pub fn open_link(link: &NetworkLink) -> Result<String, Phrase> {
    let records = networks();
    let known = (records.iter()).find(|record| id_of(record).as_ref() == Some(&link.network));
    if let Some(known) = known {
        if known.by_link.let_in_by.is_some() {
            learns_where_it_is(known, link);
            let mut nodes = known.endpoints().into_iter();
            return Ok(nodes.next().map(|node| node.url).unwrap_or_default());
        }
        let genesis = link.brings.as_ref().map(|brings| brings.genesis);
        let holds_to_its_own = known.was_reached() && !goes_by_a_word_alone(known);
        let is_another = holds_to_its_own && genesis.is_some() && genesis != known.genesis;
        if is_another {
            return Err(another(&link.network.label));
        }
    }
    let url = node_of(&link.network);
    let (opened, link) = (url.clone(), link.clone());
    edit_networks(move |records| opens(records, &opened, &link));
    Ok(url)
}

/// A new invitation to a network this device is on says where its computers are by now.
fn learns_where_it_is(known: &NetworkRecord, link: &NetworkLink) {
    let brings = (link.brings.as_ref()).filter(|brings| Some(brings.genesis) == known.genesis);
    let named = brings.map(|brings| brings.computers.clone());
    let Some((chain, named)) = known.chain().zip(named.filter(|named| !named.is_empty())) else {
        return;
    };
    on_chain(&chain, move |record| computers::takes(record, &named));
}

fn opens(records: &mut Vec<NetworkRecord>, url: &str, link: &NetworkLink) {
    let at = (records.iter()).position(|record| id_of(record).as_ref() == Some(&link.network));
    let brought = link.brings.is_some().then(|| link.to_string());
    let at = at.unwrap_or_else(|| {
        records.push(NetworkRecord::default());
        records.len() - 1
    });
    let record = &mut records[at];
    let genesis = link.brings.as_ref().map(|brings| brings.genesis);
    let is_new_or_another = !record.was_reached() || genesis != record.genesis;
    let starts_over = genesis.is_some() && is_new_or_another;
    if starts_over {
        (record.genesis, record.seated) = (None, None);
        record.by_link = ByLink::default();
    }
    if !record.was_reached() {
        record.network.clone_from(&link.network.label);
    }
    record.by_link.link = brought.or(record.by_link.link.take());
    if let Some(brings) = &link.brings {
        computers::takes(record, &brings.computers);
    }
    if !record.holds(url) {
        record.nodes.push(NodeRecord {
            url: url.to_owned(),
            ..NodeRecord::default()
        });
    }
}

/// The network known as `name` here was found, by a card this device's reach checked. An introducer that gave it finds
/// the network by its link.
pub fn note_found(name: &str, card: &ItsCard) {
    let is_introduced = card.is_introduced;
    let Known { card, seated } = &card.known;
    let genesis = card.founding.genesis();
    let (name, card, seated) = (name.to_owned(), card.clone(), seated.clone());
    edit_networks(move |records| {
        let of_it = |record: &&mut NetworkRecord| {
            let is_named = id_of(record).is_some_and(|id| id.authority() == name);
            is_named && record.genesis.is_none_or(|known| known == genesis)
        };
        let Some(record) = records.iter_mut().find(of_it) else {
            return;
        };
        if record.genesis.is_none() {
            record.network.clone_from(&card.founding.network);
            record.founded = card.founding.time;
            record.genesis = Some(genesis);
        }
        takes(record, &card, &seated);
        record.by_link.found |= is_introduced;
    });
}

/// The computers of `chain` said whether an introducer finds it by its link. True when that is news.
pub fn note_whether_found(chain: &str, found: bool) -> bool {
    let records = networks();
    let record = (records.iter()).find(|record| record.chain().as_deref() == Some(chain));
    let is_news = record.is_some_and(|record| record.by_link.found != found);
    if is_news {
        on_chain(chain, move |record| record.by_link.found = found);
    }
    is_news
}

/// What is known of the network of the node at `url` before a computer of it is asked. None where this device does not
/// find it by its link, or was let in there.
pub fn told(url: &str) -> Option<Told> {
    let record = (networks().into_iter()).find(|record| record.holds(url))?;
    let node = record.nodes.iter().find(|node| node.url == url)?;
    let is_strange = is_led_by_the_link_alone(&record, node) && record.by_link.let_in_by.is_none();
    if !is_strange {
        return None;
    }
    let comes_with_something = record.by_link.link.is_some() || record.account.is_some();
    Some(
        match card_of(&record).filter(|_| record.genesis.is_some()) {
            None => Told::Nothing,
            Some(card) if card.anyone_joins || comes_with_something => Told::Open,
            Some(_) => Told::ByInvite,
        },
    )
}

/// Whether a person opened the network of the node at `url` by a link that adds a device of theirs.
pub fn adds_a_device(url: &str) -> bool {
    let record = (networks().into_iter()).find(|record| record.holds(url));
    let lets = record
        .and_then(|record| brought(&record))
        .map(|brings| brings.lets);
    lets == Some(Lets::OwnDevice)
}

/// What the network of `chain` is known as to this device's reach, where that leads there from now on and the device's
/// key `key` did not let in the one the device links by there. It does where an introducer finds the network by its link,
/// and where this device goes itself to the computer whose card it took last.
pub fn lets_in_next(records: &[NetworkRecord], chain: &str, key: &str) -> Option<String> {
    let record = (records.iter()).find(|record| record.chain().as_deref() == Some(chain))?;
    let is_let_in = record.by_link.let_in_by.as_deref() == Some(key);
    let card = card_of(record)?;
    let introducers = introducers_of(record, Some(&card));
    let goes_itself =
        (gone_to(record, &introducers).iter()).any(|known| known.key == card.computer);
    let is_led_to = record.by_link.found || goes_itself;
    let id = id_of(record).filter(|_| is_led_to && !is_let_in)?;
    Some(id.authority())
}

/// The account of this device's key `by` holds the key the device links by on `chain`: every node of it is found by its
/// link from here on, and what was held to reach one of them alone is let go.
pub fn note_let_in(chain: &str, by: &str) {
    let by = by.to_owned();
    on_chain(chain, move |record| {
        record.by_link.let_in_by = Some(by.clone());
        record.by_link.link = None;
        for node in &mut record.nodes {
            node.access = None;
        }
    });
}

/// A computer of `chain` that linked with this device does no longer: what an account there holds is asked again.
pub fn forget_let_in(chain: &str) {
    on_chain(chain, |record| record.by_link.let_in_by = None);
}

/// Has `account`, whose key `seat` holds, hold the key this device links by on the network known as `name`: another one
/// where an account there holds that one already. From here on the network is found by its link alone, so only one that
/// is found so is asked ([`lets_in_next`]).
pub async fn lets_in(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    name: &str,
) -> Result<(), Phrase> {
    let unmade = |error: std::io::Error| phrase!(this_device_could_not_start, why = error);
    let mut key = links_by(name, false).map_err(unmade)?.to_vec();
    let reader = seat.query_signer();
    let held_by = reads_as(client, seat.network(), key.clone(), &*reader).await?;
    if held_by == Some(account) {
        return Ok(());
    }
    if held_by.is_some() {
        key = links_by(name, true).map_err(unmade)?.to_vec();
    }
    holds(client, seat, account, key, LINKS_BY).await
}

/// Has `account`, whose key `seat` holds, hold the key of the halo that runs on this device, so that every computer of
/// the network lets that halo in. Once the network lists the halo as that account's, its key has an account of its own.
pub async fn holds_a_halo(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    halo: [u8; 32],
) -> Result<(), Phrase> {
    holds(client, seat, account, halo.to_vec(), HALO_LINKS_BY).await
}

/// Has `account` hold `key`, which reads and links as it and signs nothing for it.
async fn holds(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    key: Vec<u8>,
    label: &str,
) -> Result<(), Phrase> {
    let op = Op::AddReaderKey {
        account,
        scheme: abi::Scheme::Ed25519,
        key,
        label: Some(label.to_owned()),
    };
    let landed = settled_seated(client, seat, &op).await;
    landed.map(drop).map_err(Unlanded::said)
}

/// Whether an introducer's word alone says who runs the network of `chain`: this device opened it by a link that names
/// none of its computers, and no account of its person's was ever on it here.
pub fn is_on_an_introducers_word(chain: &str) -> bool {
    let record = (networks().into_iter()).find(|record| record.chain().as_deref() == Some(chain));
    record.as_ref().is_some_and(goes_by_a_word_alone)
}

fn goes_by_a_word_alone(record: &NetworkRecord) -> bool {
    let is_new_here = record.account.is_none() && record.by_link.let_in_by.is_none();
    let is_opened_by_link = (record.nodes.iter()).all(|node| opened_at(&node.url).is_some());
    is_new_here && is_opened_by_link && brought(record).is_none()
}

/// Whether the computers this device takes for those of the network of `chain` are the ones whose keys are `were`, or
/// follow on from them.
pub async fn follow_on(chain: &str, were: Vec<Vec<u8>>) -> bool {
    let record = (networks().into_iter()).find(|record| record.chain().as_deref() == Some(chain));
    let Some(record) = record else {
        return false;
    };
    let Some((genesis, seated)) = record.genesis.zip(seated_of(&record)) else {
        return false;
    };
    let now = seated.set();
    let before = Trust {
        validators: were,
        ..seated
    };
    let set = before.set();
    if set == now {
        return true;
    }
    let Some((_, network)) = network_of(&record) else {
        return false;
    };
    let from_before = Network {
        sought: Sought::Known(GoesBy { genesis, set }),
        ..network
    };
    let known = looked_up(from_before).await;
    known.is_some_and(|known| known.seated.set() == now)
}

/// The invite the network of the node at `url` was opened with, while it is not spent.
pub(super) fn invite_at(records: &[NetworkRecord], url: &str) -> Option<Invite> {
    let record = records.iter().find(|record| record.holds(url))?;
    match brought(record)?.lets {
        Lets::Invited(secret) => Some(Invite(secret)),
        Lets::OwnDevice => None,
    }
}

pub(super) fn spend_invite(records: &mut [NetworkRecord], url: &str) {
    let of_it = records.iter_mut().find(|record| record.holds(url));
    if let Some(record) = of_it {
        record.by_link.link = None;
    }
}

/// Whether the node at `url` is one its network's link leads to.
pub fn is_led_by_the_link(records: &[NetworkRecord], url: &str) -> bool {
    let record = records.iter().find(|record| record.holds(url));
    record.is_some_and(|record| {
        let node = record.nodes.iter().find(|node| node.url == url);
        let by_it_alone = node.is_some_and(|node| is_led_by_the_link_alone(record, node));
        by_it_alone || record.by_link.let_in_by.is_some()
    })
}

/// The link of the network of the node at `url` as a person types it. None where no introducer finds that network by its
/// link, or only another than the one every app asks.
pub fn short_link(records: &[NetworkRecord], url: &str) -> Option<ShortLink> {
    let record = found_at(records, url)?;
    let (_, network) = network_of(record)?;
    let is_asked_anyway =
        (network.introducers.iter()).any(|introducer| introducer.key == default_introducer().key);
    let link = NetworkLink {
        network: id_of(record).filter(|_| is_asked_anyway)?,
        brings: None,
    };
    Some(ShortLink {
        link: link.to_string(),
        anyone_joins: card_of(record)?.anyone_joins,
    })
}

fn found_at<'a>(records: &'a [NetworkRecord], url: &str) -> Option<&'a NetworkRecord> {
    let mut of_it = records.iter().filter(|record| record.holds(url));
    of_it.find(|record| record.by_link.found)
}

/// The link that lets whom it says into the network of the node at `url`. It names who introduces a device there, or
/// where the computers are on their own networks where the network lists nobody. None where an introducer it lists does
/// not find it by its link, since a network chooses to be found so and takes that back, and where nothing leads there.
pub fn link_into(records: &[NetworkRecord], url: &str, lets: Lets) -> Option<String> {
    let record = records.iter().find(|record| record.holds(url))?;
    let card = card_of(record)?;
    let computers = match lists_nobody(record)? {
        true => Some(computers::named_in_a_link(record)).filter(|named| !named.is_empty())?,
        false if record.by_link.found => Vec::new(),
        false => return None,
    };
    Some(card.link(lets, computers)?.to_string())
}

/// Has the node of `client` say where it is by now, where links into its network name that.
pub(super) async fn hears_where_it_is(client: &RpcClient) {
    let records = networks();
    let record = (records.iter()).find(|record| record.holds(client.endpoint()));
    let chain = record.and_then(NetworkRecord::chain);
    let Some(chain) = chain.filter(|chain| is_gone_to_unintroduced(&records, chain)) else {
        return;
    };
    if let Some(said) = where_it_is(client).await {
        note_whereabouts(&chain, &said);
    }
}

/// Where the computer of the node of `client` is, which it tells its network's own alone: `client` reads by such a key.
pub async fn where_it_is(client: &RpcClient) -> Option<Whereabouts> {
    let said = client.whereabouts().await.inspect_err(|error| {
        tracing::warn!(target: "ducktape::app", %error, "the node did not say where it is");
    });
    said.ok().flatten()
}

/// The link that adds another device, or a computer, of whoever this device is on the network of the node at `url`.
pub fn link_of_a_device(url: &str) -> Option<String> {
    link_into(&networks(), url, Lets::OwnDevice)
}

fn another(network: &str) -> Phrase {
    let device = crate::contract::os().facts().device_noun;
    phrase!(this_link_now_leads_to, network, device)
}

/// What a person reads where the link of the node at `url` led to another network than the one this device knows by it.
pub fn leads_elsewhere(url: &str) -> Phrase {
    let record = (networks().into_iter()).find(|record| record.holds(url));
    another(record.as_ref().map_or("", |record| &record.network))
}

/// A node of `status` answered at `url`: whether it is of another network than the one that link names.
pub fn is_another(url: &str, genesis: &[u8; 32]) -> Option<Phrase> {
    let record = (networks().into_iter()).find(|record| record.holds(url))?;
    let node = record.nodes.iter().find(|node| node.url == url);
    let known = record
        .genesis
        .filter(|_| node.is_some_and(|node| is_led_by_the_link_alone(&record, node)))?;
    (known != *genesis).then(|| another(&record.network))
}

#[cfg(test)]
mod tests;
