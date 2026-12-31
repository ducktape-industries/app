//! The networks this device knows, one record per chain under `networks` in prefs.json, in the
//! order they stand on the rail: the nodes that reach it and what this device keeps for it.
//! A record leaves with its last node; the keys an earlier build kept apart are read by `former`.

use std::collections::{BTreeMap, BTreeSet};

use ducktape_locale::Phrase;
pub use noded_client::endpoint::has_address;
use noded_client::endpoint::{address_now, host_of};
use noded_client::keyring::bind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::door::HeardDoor;
use super::prefs::{edit_prefs, read_prefs};
use crate::disk::Landing;

mod former;

const KEPT: &str = "networks";

/// The node of `network` at `url` in one word: where it answers now, or the network's name where it has no address.
pub fn named(network: &str, url: &str) -> String {
    match has_address(url) {
        true => address_now(url),
        false => network.to_owned(),
    }
}

/// The node of `network` at `url` as a list names it: the network, and the node's host where it has
/// one.
pub fn placed(network: &str, url: &str) -> String {
    match has_address(url) {
        true => format!("{network} · {}", host_of(&address_now(url))),
        false => network.to_owned(),
    }
}

/// One chain this device knows: the facts it keeps for it, each here and nowhere else.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkRecord {
    pub network: String,
    /// The network's founding time, as its nodes report it.
    pub founded: u64,
    /// Its genesis block; none while no node of it answered, and then the record holds one node.
    #[serde(with = "digest")]
    pub genesis: Option<[u8; 32]>,
    pub block_time_ms: Option<u64>,
    /// The wall second a node of it last answered this device; none while one answers.
    pub answered: Option<i64>,
    #[serde(with = "digest")]
    pub picture: Option<[u8; 32]>,
    /// This device's key holds an account there.
    pub signed_in: bool,
    /// The account it last held there, by its number.
    pub account: Option<u64>,
    /// The key that account was named for, and its name.
    pub holder: Option<Holder>,
    pub face: Option<Face>,
    /// The person chose to read this network without an account.
    pub without_account: bool,
    pub halo_off: bool,
    /// The person's word on each program's notices.
    pub notices: BTreeMap<String, String>,
    /// The programs a pane of this device ever opened there.
    pub opened: BTreeSet<String>,
    /// The computers this device last checked its blocks to come from (`backend/known_by.rs`), in hex.
    pub seated: Option<String>,
    pub by_link: ByLink,
    /// The web address that one of its computers registered, as they last said.
    pub on_the_web: Option<String>,
    pub ended: Option<NetworkEnded>,
    pub nodes: Vec<NodeRecord>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkEnded {
    pub by: Option<u64>,
    pub name: Option<String>,
    pub at: u64,
}

/// What this device opens a network by from anywhere (`backend/by_link.rs`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ByLink {
    /// The link a person opened it by, until what it brings is used up.
    pub link: Option<String>,
    /// The newest card of the network, in hex.
    pub card: Option<String>,
    /// The key of this device whose account let in the one it links by there.
    pub let_in_by: Option<String>,
    /// Whether an introducer finds the network by its link, as its computers last said, or as one that led this device
    /// there showed.
    pub found: bool,
    /// Whether the introducer every app asks finds it so, as its computers last said. None before they did.
    pub every_app_finds: Option<bool>,
    /// Where the network's computers are, as they or a link said (`backend/by_link/computers.rs`).
    pub computers: Vec<KnownComputer>,
}

/// A computer by its key in hex, and the `host:port` of its halo at each address known of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnownComputer {
    pub key: String,
    /// On a network of its own: its Wi-Fi, or a private one.
    pub inside: Vec<String>,
    /// On the internet, which only the network's own may learn.
    pub outside: Vec<String>,
    /// Where the link this device was given last says it is, as anybody may have written: the computer said the others.
    pub named: Vec<String>,
}

impl KnownComputer {
    pub fn is_somewhere(&self) -> bool {
        let at = [&self.inside, &self.outside, &self.named];
        at.iter().any(|at| !at.is_empty())
    }
}

/// Whose this device is on a network until a node there answers: the key its nodes last named an
/// account for, and that account's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    pub key: String,
    pub name: String,
}

/// What a network said of its account's picture, kept once this device drew it; an account nobody spoke of has no `Face`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Face {
    #[serde(with = "digest")]
    pub picture: Option<[u8; 32]>,
}

/// One node of a network, and how this device reaches it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NodeRecord {
    pub url: String,
    /// Its place among every node reached: the highest was reached last.
    pub reached: u64,
    pub verify: bool,
    /// The node that answered there last.
    #[serde(with = "digest")]
    pub node: Option<[u8; 32]>,
    pub access: Option<Access>,
    pub door: Option<HeardDoor>,
}

/// A node's access info as text, this device's proof for the node in hex, and the halo key of this
/// device that proof was signed for: none beside one kept before that was written down.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Access {
    pub pass: String,
    pub proof: Option<String>,
    pub halo: Option<String>,
}

/// A node URL this device connected to, and the network it is of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentEndpoint {
    pub url: String,
    pub network: String,
    pub founded: u64,
    pub genesis: Option<[u8; 32]>,
    pub signed_in: bool,
}

/// A network as a page remembers it: its genesis, or its name and founding time before one is known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetworkPlace {
    pub network: String,
    pub founded: u64,
    pub genesis: Option<[u8; 32]>,
}

impl NetworkPlace {
    pub fn is(&self, other: &NetworkPlace) -> bool {
        match (self.genesis, other.genesis) {
            (Some(ours), Some(theirs)) => ours == theirs,
            _ => self.network == other.network && self.founded == other.founded,
        }
    }
}

impl RecentEndpoint {
    /// The node's host and port, the URL without its scheme; its network's name where it has no
    /// address.
    pub fn host(&self) -> String {
        host_of(&self.named()).to_owned()
    }

    /// The node in one word ([`named`]).
    pub fn named(&self) -> String {
        named(&self.network, &self.url)
    }

    /// The network's name.
    pub fn name(&self) -> String {
        self.network.clone()
    }

    /// How a list names this node ([`placed`]).
    pub fn label(&self) -> String {
        placed(&self.network, &self.url)
    }
}

impl NetworkRecord {
    /// The chain id it is told apart by, once its genesis is known.
    pub fn chain(&self) -> Option<String> {
        (self.genesis).map(|genesis| crate::runtime::chain_named(&self.network, &genesis))
    }

    fn is_chain(&self, chain: &str) -> bool {
        self.chain().as_deref() == Some(chain)
    }

    pub(super) fn holds(&self, url: &str) -> bool {
        self.nodes.iter().any(|node| node.url == url)
    }

    #[cfg(feature = "reach")]
    pub(super) fn was_reached(&self) -> bool {
        self.nodes.iter().any(|node| node.reached > 0)
    }

    pub(super) fn node_mut(&mut self, url: &str) -> Option<&mut NodeRecord> {
        self.nodes.iter_mut().find(|node| node.url == url)
    }

    fn endpoint(&self, node: &NodeRecord) -> RecentEndpoint {
        RecentEndpoint {
            url: node.url.clone(),
            network: self.network.clone(),
            founded: self.founded,
            genesis: self.genesis,
            signed_in: self.signed_in,
        }
    }

    /// Its nodes, most recent first.
    pub fn endpoints(&self) -> Vec<RecentEndpoint> {
        recent_of(std::slice::from_ref(self))
    }
}

/// The networks this device knows, in the order they stand on the rail.
pub fn networks() -> Vec<NetworkRecord> {
    networks_in(&read_prefs().unwrap_or_default())
}

/// The networks `prefs` names. A record that does not read is dropped; the rest stand.
pub fn networks_in(prefs: &Value) -> Vec<NetworkRecord> {
    match prefs[KEPT].as_array() {
        Some(records) => (records.iter())
            .filter_map(|record| NetworkRecord::deserialize(record).ok())
            .collect(),
        None => former::networks_in(prefs),
    }
}

/// Whether `prefs` ever kept a network: the list stays once written, empty where every one was let go.
pub(super) fn ever_kept(prefs: &Value) -> bool {
    prefs[KEPT].is_array() || !former::networks_in(prefs).is_empty()
}

/// Changes the records and keeps them, less every one with no node left or with the chain id of one
/// before it. Every reader hears of it now, and again where the device refuses it, when they stand
/// as they did.
pub(crate) fn edit_networks(change: impl Fn(&mut Vec<NetworkRecord>) + Send + Sync + 'static) {
    let landing = changed(change);
    drop(rt::task::spawn(async move {
        if landing.await.is_err() {
            moves::moved();
        }
    }));
}

fn changed(change: impl Fn(&mut Vec<NetworkRecord>) + Send + Sync + 'static) -> Landing {
    moves::moving(|| {
        let before = networks();
        let landing = edit_prefs(move |prefs| {
            let mut records = networks_in(prefs);
            change(&mut records);
            records.retain(|record| !record.nodes.is_empty());
            let mut chains = BTreeSet::new();
            records.retain(|record| record.chain().is_none_or(|chain| chains.insert(chain)));
            former::remove(prefs);
            prefs[KEPT] = serde_json::json!(records);
        });
        (networks() != before, landing)
    })
}

/// The key folder this device keeps for a network, bound to its genesis on first ask. Every network
/// known here binds its own first, so one met later under a known name never takes it.
pub async fn keyring_of(
    network: String,
    founded: u64,
    genesis: [u8; 32],
) -> Result<String, Phrase> {
    told_apart(&network, &genesis)?;
    let os = crate::contract::os();
    let (disk, remotes) = (os.disk(), &os.dirs().remotes);
    for record in networks() {
        let Some(genesis) = record.genesis else {
            continue;
        };
        if let Err(error) = bind(disk, remotes, &record.network, record.founded, &genesis).await {
            let error = error.english();
            tracing::warn!(target: "ducktape::app", %error, network = %record.network, "no key folder bound");
        }
    }
    bind(disk, remotes, &network, founded, &genesis).await
}

/// Refuses a network whose chain id another one known here has: records, notices and links are
/// found by that id, which holds a few bytes of the genesis.
pub(super) fn told_apart(network: &str, genesis: &[u8; 32]) -> Result<(), Phrase> {
    let chain = crate::runtime::chain_named(network, genesis);
    let other = (networks().iter())
        .any(|record| record.is_chain(&chain) & (record.genesis != Some(*genesis)));
    match other {
        true => Err(phrase!(this_device_already_knows_another, chain)),
        false => Ok(()),
    }
}

/// The records `nodes` make, each noted from the last to the first.
#[cfg(any(test, feature = "test-support"))]
pub fn records_of(nodes: Vec<RecentEndpoint>) -> Vec<NetworkRecord> {
    let mut records = Vec::new();
    for node in nodes.into_iter().rev() {
        note(&mut records, node, None);
        records.retain(|record| !record.nodes.is_empty());
    }
    records.sort_by_key(|record| {
        std::cmp::Reverse(record.nodes.iter().map(|node| node.reached).max())
    });
    records
}

/// Node URLs this device connected to, most recent first.
pub fn recent_endpoints() -> Vec<RecentEndpoint> {
    recent_of(&networks())
}

/// The nodes of `records`, most recent first.
pub fn recent_of(records: &[NetworkRecord]) -> Vec<RecentEndpoint> {
    let mut nodes: Vec<(u64, RecentEndpoint)> = (records.iter())
        .flat_map(|record| (record.nodes.iter()).map(|node| (node.reached, record.endpoint(node))))
        .collect();
    nodes.sort_by_key(|(reached, _)| std::cmp::Reverse(*reached));
    nodes.into_iter().map(|(_, node)| node).collect()
}

/// A node opened from access info, not reached yet: a record of its own until it answers.
#[cfg(feature = "reach")]
pub(super) fn add_unreached(url: &str, network: &str) {
    let (url, network) = (url.to_owned(), network.to_owned());
    edit_networks(move |records| add(records, &url, &network));
}

#[cfg(feature = "reach")]
fn add(records: &mut Vec<NetworkRecord>, url: &str, network: &str) {
    if records.iter().any(|known| known.holds(url)) {
        return;
    }
    records.push(NetworkRecord {
        network: network.to_owned(),
        nodes: vec![NodeRecord {
            url: url.to_owned(),
            ..NodeRecord::default()
        }],
        ..NetworkRecord::default()
    });
}

/// A node answered as one of the network `entry` names: it stands first among the nodes, in the
/// record of that chain. `verify` is the person's choice for it, when this attempt made one.
pub fn note_endpoint(entry: RecentEndpoint, verify: Option<bool>) {
    edit_networks(move |records| note(records, entry.clone(), verify));
}

fn note(records: &mut Vec<NetworkRecord>, entry: RecentEndpoint, verify: Option<bool>) {
    let others = (records.iter().flat_map(|record| &record.nodes))
        .filter(|node| node.url != entry.url)
        .map(|node| node.reached)
        .max()
        .unwrap_or_default();
    let from = records.iter().position(|record| record.holds(&entry.url));
    let of_its_chain = (entry.genesis.is_some())
        .then(|| {
            records
                .iter()
                .position(|record| record.genesis == entry.genesis)
        })
        .flatten();
    let of_no_chain_yet = from.filter(|at| records[*at].genesis.is_none());
    let to = of_its_chain.or(of_no_chain_yet).unwrap_or(records.len());
    if to == records.len() {
        records.push(NetworkRecord::default());
    }
    let mut node = from
        .and_then(|from| {
            let at = records[from]
                .nodes
                .iter()
                .position(|node| node.url == entry.url)?;
            Some(records[from].nodes.remove(at))
        })
        .unwrap_or_else(|| NodeRecord {
            url: entry.url.clone(),
            ..NodeRecord::default()
        });
    node.reached = node.reached.max(others + 1);
    let stayed = from == Some(to);
    node.verify = verify.unwrap_or(node.verify & stayed);
    let record = &mut records[to];
    let renamed = record.network != entry.network || record.founded != entry.founded;
    record.signed_in = entry.signed_in | (record.signed_in & !renamed);
    if renamed {
        (record.account, record.holder, record.face) = (None, None, None);
        record.without_account = false;
    }
    record.network = entry.network;
    record.founded = entry.founded;
    record.genesis = record.genesis.or(entry.genesis);
    record.nodes.push(node);
}

/// This device's key holds `account` on the network of the node at `url`, or none there.
pub fn note_account(url: &str, account: Option<(u64, Holder)>) {
    let url = url.to_owned();
    edit_networks(move |records| {
        for record in records.iter_mut().filter(|record| record.holds(&url)) {
            record.signed_in = account.is_some();
            let another = record.account != account.as_ref().map(|(number, _)| *number);
            if another {
                record.face = None;
                record.by_link.let_in_by = None;
            }
            (record.account, record.holder) = account.clone().unzip();
            record.without_account &= account.is_none();
        }
    });
}

pub fn note_without_account(url: &str) {
    let url = url.to_owned();
    edit_networks(move |records| {
        for record in records.iter_mut().filter(|record| record.holds(&url)) {
            record.without_account = record.account.is_none();
        }
    });
}

pub(crate) fn note_block_time(genesis: &[u8; 32], ms: u64) {
    let genesis = *genesis;
    edit_networks(move |records| {
        let known = (records.iter_mut()).find(|record| record.genesis == Some(genesis));
        if let Some(record) = known {
            record.block_time_ms = Some(ms);
        }
    });
}

pub(crate) fn note_answered(genesis: &[u8; 32], at: Option<i64>) {
    let genesis = *genesis;
    edit_networks(move |records| {
        let known = (records.iter_mut()).find(|record| record.genesis == Some(genesis));
        if let Some(record) = known {
            record.answered = at;
        }
    });
}

impl NetworkEnded {
    fn named_as(self, known: Option<&NetworkEnded>) -> NetworkEnded {
        let of_it = known.filter(|known| (known.by, known.at) == (self.by, self.at));
        let name = self.name.or_else(|| of_it?.name.clone());
        NetworkEnded { name, ..self }
    }
}

pub(crate) fn note_ended(chain: &str, ended: Option<NetworkEnded>) -> bool {
    let records = networks();
    let record = records.iter().find(|record| record.is_chain(chain));
    let known = record.and_then(|record| record.ended.as_ref());
    let ended = ended.map(|ended| ended.named_as(known));
    let is_news = record.is_some_and(|record| record.ended != ended);
    if is_news {
        on_chain(chain, move |record| record.ended.clone_from(&ended));
    }
    is_news
}

/// The network's picture, as its nodes last named it.
pub(crate) fn note_picture(genesis: &[u8; 32], picture: Option<[u8; 32]>) {
    let genesis = *genesis;
    edit_networks(move |records| {
        let known = (records.iter_mut()).find(|record| record.genesis == Some(genesis));
        if let Some(record) = known {
            record.picture = picture;
        }
    });
}

pub(crate) fn note_face(genesis: &[u8; 32], picture: Option<[u8; 32]>) {
    let genesis = *genesis;
    edit_networks(move |records| {
        let held = (records.iter_mut())
            .find(|record| record.genesis == Some(genesis) && record.account.is_some());
        if let Some(record) = held {
            record.face = Some(Face { picture });
        }
    });
}

/// `node` answered at `url`.
#[cfg(feature = "reach")]
pub(crate) fn note_node(url: &str, node: [u8; 32]) {
    let is_known = |record: &NetworkRecord| {
        (record.nodes.iter()).any(|known| known.url == url && known.node == Some(node))
    };
    if networks().iter().any(is_known) {
        return;
    }
    let url = url.to_owned();
    edit_networks(move |records| {
        if let Some(known) = records.iter_mut().find_map(|record| record.node_mut(&url)) {
            known.node = Some(node);
        }
    });
}

/// Drops the node at `url`, and its network with everything kept for it when it was the last.
pub fn forget_endpoint(url: &str) {
    let url = url.to_owned();
    edit_networks(move |records| {
        for record in records {
            record.nodes.retain(|node| node.url != url);
        }
    });
}

/// The network `node` is of moves to stand before the network at place `before` on the rail, as it
/// stands now; at the end when `before` is past the last.
pub fn move_network(node: &str, before: usize) {
    let node = node.to_owned();
    edit_networks(move |records| {
        let Some(from) = records.iter().position(|record| record.holds(&node)) else {
            return;
        };
        let record = records.remove(from);
        let to = match from < before {
            true => before - 1,
            false => before,
        };
        records.insert(to.min(records.len()), record);
    });
}

/// Whether the person has everything the node at `url` answers for `chain` verified.
pub fn load_verification(chain: &str, url: &str) -> bool {
    verified_in(&networks(), chain, url)
}

pub(crate) fn verified_in(records: &[NetworkRecord], chain: &str, url: &str) -> bool {
    (records.iter().filter(|record| record.is_chain(chain)))
        .flat_map(|record| &record.nodes)
        .any(|node| node.url == url && node.verify)
}

pub fn save_verification(chain: &str, url: &str, verified: bool) {
    let url = url.to_owned();
    on_chain(chain, move |record| {
        if let Some(node) = record.node_mut(&url) {
            node.verify = verified;
        }
    });
}

pub fn save_halo_on(chain: &str, on: bool) {
    on_chain(chain, move |record| record.halo_off = !on);
}

pub(crate) fn save_notices(
    chain: &str,
    change: impl Fn(&mut BTreeMap<String, String>) + Send + Sync + 'static,
) {
    on_chain(chain, move |record| change(&mut record.notices));
}

pub(super) fn named_key(chain: &str) -> Option<String> {
    let record = (networks().into_iter()).find(|record| record.is_chain(chain))?;
    record.holder.map(|holder| holder.key)
}

pub(crate) fn load_opened(chain: &str) -> BTreeSet<String> {
    (networks().into_iter())
        .find(|record| record.is_chain(chain))
        .map(|record| record.opened)
        .unwrap_or_default()
}

pub(crate) fn save_opened(chain: &str, programs: impl IntoIterator<Item = String>) {
    let programs: Vec<String> = programs.into_iter().collect();
    on_chain(chain, move |record| {
        record.opened.extend(programs.iter().cloned())
    });
}

pub(super) fn on_chain(chain: &str, change: impl Fn(&mut NetworkRecord) + Send + Sync + 'static) {
    let chain = chain.to_owned();
    edit_networks(move |records| {
        if let Some(record) = records.iter_mut().find(|record| record.is_chain(&chain)) {
            change(record);
        }
    });
}

#[cfg(feature = "reach")]
pub(super) fn access_of<'a>(records: &'a [NetworkRecord], url: &str) -> Option<&'a Access> {
    (records.iter().flat_map(|record| &record.nodes))
        .find(|node| node.url == url)
        .and_then(|node| node.access.as_ref())
}

#[cfg(feature = "reach")]
pub(super) fn keep_access(records: &mut [NetworkRecord], url: &str, access: Option<Access>) {
    if let Some(node) = records.iter_mut().find_map(|record| record.node_mut(url)) {
        node.access = access;
    }
}

mod digest {
    use serde::{Deserialize as _, Deserializer, Serialize as _, Serializer};

    pub(super) fn of(text: &str) -> Option<[u8; 32]> {
        noded_client::hex::hex_decode(text).ok()?.try_into().ok()
    }

    pub(super) fn serialize<S: Serializer>(
        digest: &Option<[u8; 32]>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let text = digest.map(|digest| noded_client::hex::hex_encode(&digest));
        text.serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<[u8; 32]>, D::Error> {
        let text = Option::<String>::deserialize(deserializer)?;
        Ok(text.and_then(|text| of(&text)))
    }
}

pub(crate) mod moves {
    //! Who hears that the records moved, whichever thread moved them. A test's records are its own
    //! thread's, and so are its watchers.

    use std::sync::{Mutex, MutexGuard, PoisonError};

    struct Moves {
        count: u64,
        watchers: Vec<async_channel::Sender<()>>,
    }

    impl Moves {
        fn moved(&mut self) {
            self.count += 1;
            self.watchers.retain(|watcher| {
                !matches!(
                    watcher.try_send(()),
                    Err(async_channel::TrySendError::Closed(()))
                )
            });
        }
    }

    /// The records' moves, held while the records change: a thread that finds them moved finds that counted.
    pub(super) struct Counted(Mutex<Moves>);

    impl Counted {
        pub(super) const fn new() -> Self {
            Self(Mutex::new(Moves {
                count: 0,
                watchers: Vec::new(),
            }))
        }

        fn held(&self) -> MutexGuard<'_, Moves> {
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }

        /// Runs `change`, which says whether it moved the records.
        pub(super) fn moving<R>(&self, change: impl FnOnce() -> (bool, R)) -> R {
            let mut moves = self.held();
            let (moved, done) = change();
            if moved {
                moves.moved();
            }
            done
        }

        pub(super) fn count(&self) -> u64 {
            self.held().count
        }

        #[cfg(test)]
        pub(super) fn is_held(&self) -> bool {
            self.0.try_lock().is_err()
        }
    }

    #[cfg(not(any(test, feature = "test-support")))]
    static MOVES: Counted = Counted::new();

    #[cfg(any(test, feature = "test-support"))]
    thread_local! {
        static MOVES: Counted = const { Counted::new() };
    }

    fn with<R>(act: impl FnOnce(&Counted) -> R) -> R {
        #[cfg(not(any(test, feature = "test-support")))]
        return act(&MOVES);
        #[cfg(any(test, feature = "test-support"))]
        MOVES.with(act)
    }

    pub(super) fn moving<R>(change: impl FnOnce() -> (bool, R)) -> R {
        with(|moves| moves.moving(change))
    }

    pub(super) fn moved() {
        moving(|| (true, ()));
    }

    /// How many times the records moved: a value read off them stands while this does.
    pub(crate) fn count() -> u64 {
        with(Counted::count)
    }

    pub(crate) fn watch() -> async_channel::Receiver<()> {
        let (sender, receiver) = async_channel::bounded(1);
        with(|moves| moves.held().watchers.push(sender));
        receiver
    }
}

#[cfg(test)]
mod tests;
