//! The networks this device knows, one row for each record `Known` holds: the node in hand marked,
//! and what a switcher or the manager offers on each row. Every shell draws these rows and hands
//! what is picked, as a `NetworkAction`, to its one handler.

use super::{End, KnownState, SessionState, Wearer};
use crate::backend::{NetworkPlace, NetworkRecord, RecentEndpoint};
use crate::locale::{Phrase, Tongue, Words};
use crate::render::Worn;
use std::collections::BTreeMap;

/// One network this device reached, with its nodes most recent first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownNetwork {
    /// The name its nodes report.
    pub name: String,
    /// Its founding time, which tells two chains with one name apart.
    pub founded: u64,
    /// Its genesis, once one of its nodes reported it.
    pub genesis: Option<[u8; 32]>,
    pub mark: Worn,
    /// Another network this device knows carries the same name.
    pub shares_its_name: bool,
    /// Its nodes, most recent first; never empty.
    pub nodes: Vec<RecentEndpoint>,
    /// The node of it in hand, when one is.
    pub in_hand: Option<String>,
    /// Whether the node in hand verifies everything, when it is this network's and answers.
    pub verifying: Option<bool>,
    pub ended: Option<End>,
}

/// What a row hands its shell's handler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetworkAction {
    /// Show this node's network: the one the shell already holds, else reached anew.
    Switch(String),
    /// Open Connect, where a network is added, beside the network in hand, which keeps its windows.
    Add,
    /// Open the manager.
    Manage,
    /// Open this node's network in a copy of the app of its own.
    Apart(String),
    /// Stand this node's network before the network at this place on the rail, last past the end.
    Move(String, usize),
    /// Take this node off the list, its network keeping another.
    Forget(String),
    /// Forget this node's network with every node of it, left first where it is open. A shell asks the person before it
    /// ([`KnownNetwork::asks_to_forget`]).
    Leave(String),
    /// Verify everything on the node in hand, or stop.
    Verify(bool),
}

/// What is asked before a network is forgotten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForgetAsk {
    pub title: Words,
    pub said: Words,
    pub forget: Words,
}

/// Where rows are drawn: a switcher only switches, the rail's tile menu switches and opens apart,
/// the manager opens apart and verifies, and moves only to a node (`node_offers`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Switcher,
    /// The menu a tile of the desktop's network rail opens.
    Rail,
    /// The desktop's Settings › Networks.
    Manager,
}

/// The networks `records` hold, in their order; a row shares its name when another row carries it.
pub fn known_networks(records: &[NetworkRecord]) -> Vec<KnownNetwork> {
    (records.iter())
        .filter(|record| !record.nodes.is_empty())
        .map(|record| KnownNetwork {
            name: record.network.clone(),
            founded: record.founded,
            genesis: record.genesis,
            mark: Worn::Nothing,
            shares_its_name: (records.iter())
                .filter(|other| other.network == record.network)
                .count()
                > 1,
            nodes: record.endpoints(),
            in_hand: None,
            verifying: None,
            ended: End::of(record),
        })
        .collect()
}

/// The networks `known` lists in the order they stand on the rail, the session's node in hand and
/// its verification marked on its row.
pub fn networks_of(known: &KnownState, state: &SessionState) -> Vec<KnownNetwork> {
    let mut networks = known_networks(&known.networks);
    for network in &mut networks {
        if let Some(genesis) = &network.genesis {
            network.mark = known.worn_by(Wearer::Network(*genesis));
        }
        if network.holds(&state.connected_rpc) {
            network.in_hand = Some(state.connected_rpc.clone());
            network.verifying = state.connected.then_some(state.verify_everything);
        }
    }
    networks
}

/// What a notice says it came from, by its network's chain: the name every list gives that network.
/// None while this device knows one network, whose notices are told from no other's.
pub fn names_beside_notices(records: &[NetworkRecord]) -> BTreeMap<String, String> {
    let networks = known_networks(records);
    if networks.len() < 2 {
        return BTreeMap::new();
    }
    let named = |network: &KnownNetwork| Some((network.chain()?, network.label()));
    networks.iter().filter_map(named).collect()
}

/// The node a path that wants one node of `chain` reaches: that network's most recent.
pub fn node_of_chain(records: &[NetworkRecord], chain: &str) -> Option<String> {
    nodes_of_chain(records, chain).into_iter().next()
}

pub fn nodes_of_chain(records: &[NetworkRecord], chain: &str) -> Vec<String> {
    let network = (known_networks(records).into_iter())
        .find(|network| network.chain().as_deref() == Some(chain));
    network.map_or_else(Vec::new, |network| network.urls())
}

/// The chain id of the network `url` is a node of.
pub fn chain_of_node(records: &[NetworkRecord], url: &str) -> Option<String> {
    known_networks(records)
        .into_iter()
        .find(|network| network.holds(url))
        .and_then(|network| network.chain())
}

impl KnownNetwork {
    /// What tells it apart from another, for a page to remember it by.
    pub fn place(&self) -> NetworkPlace {
        NetworkPlace {
            network: self.name.clone(),
            founded: self.founded,
            genesis: self.genesis,
        }
    }

    /// The node a path that wants one node of this network reaches: its most recent.
    pub fn node(&self) -> &str {
        &self.nodes[0].url
    }

    /// Where its nodes are reached, most recent first.
    pub fn urls(&self) -> Vec<String> {
        self.nodes.iter().map(|node| node.url.clone()).collect()
    }

    /// The node at `url` is one of its nodes.
    pub fn holds(&self, url: &str) -> bool {
        self.nodes.iter().any(|node| node.url == url)
    }

    /// The node of it in hand, else its most recent.
    pub fn node_in_use(&self) -> &RecentEndpoint {
        self.in_hand
            .as_ref()
            .and_then(|url| self.nodes.iter().find(|node| &node.url == url))
            .unwrap_or(&self.nodes[0])
    }

    /// The node in hand is one of its nodes.
    pub fn current(&self) -> bool {
        self.in_hand.is_some()
    }

    /// The chain id it is told apart by, once its genesis is known.
    pub fn chain(&self) -> Option<String> {
        (self.genesis).map(|genesis| crate::runtime::chain_named(&self.name, &genesis))
    }

    fn links_name_it(&self) -> bool {
        self.chain()
            .is_some_and(|chain| chain.parse::<ducklink::ChainId>().is_ok())
    }

    /// How a list names it: its name, or which chain it is when another row shares the name; its
    /// node's host until one of its nodes said a name.
    pub fn label(&self) -> String {
        match (self.shares_its_name, self.chain()) {
            _ if self.name.is_empty() => self.node_in_use().host(),
            (false, _) => self.name.clone(),
            (true, Some(chain)) => chain,
            (true, None) => format!("{} · {}", self.name, self.node_in_use().host()),
        }
    }

    pub fn beside(&self, t: Tongue) -> Words {
        match &self.ended {
            Some(end) => end.in_a_list(t),
            None => Words::as_is(self.node_in_use().host()),
        }
    }

    /// The chain id that tells it apart from another row of its name, when one shares it.
    pub fn chain_told_apart(&self) -> Option<String> {
        self.shares_its_name.then(|| self.chain()).flatten()
    }

    /// What its row offers on `surface`. `separable` says the shell opens a network apart.
    pub fn offers(&self, surface: Surface, separable: bool) -> Vec<NetworkAction> {
        let switch = (!self.current()).then(|| NetworkAction::Switch(self.node().to_owned()));
        let opens_apart = separable & !self.current() & self.links_name_it();
        let apart = opens_apart.then(|| NetworkAction::Apart(self.node().to_owned()));
        match surface {
            Surface::Switcher => switch.into_iter().collect(),
            Surface::Rail => switch.into_iter().chain(apart).collect(),
            Surface::Manager => apart
                .into_iter()
                .chain(self.verifying.map(|on| NetworkAction::Verify(!on)))
                .collect(),
        }
    }

    /// What the manager offers on one of its nodes: reaching it and forgetting it, unless it is in hand. The last node
    /// is forgotten only with the network, which is asked for by itself ([`NetworkAction::Leave`]).
    pub fn node_offers(&self, node: &RecentEndpoint) -> Vec<NetworkAction> {
        let in_hand = self.in_hand.as_deref() == Some(node.url.as_str());
        if in_hand {
            return Vec::new();
        }
        let keeps_another = self.nodes.len() > 1;
        let forget = keeps_another.then(|| NetworkAction::Forget(node.url.clone()));
        std::iter::once(NetworkAction::Switch(node.url.clone()))
            .chain(forget)
            .collect()
    }

    /// What a person reads before this network is forgotten here: what goes, what stays, and what coming back takes.
    /// `leaves` says a window here is on it; `device` names what they hold.
    pub fn asks_to_forget(&self, leaves: bool, device: Phrase, t: Tongue) -> ForgetAsk {
        let (name, t) = (self.label(), t.asking());
        let said = match (&self.ended, leaves) {
            (Some(_), _) => say!(t, name_has_ended_once_this, name, here = device),
            (None, true) => say!(t, device_leaves_and_drops, here = device, name),
            (None, false) => say!(t, device_drops_what_it_keeps, here = device, name),
        };
        ForgetAsk {
            title: say!(t, forget_name, name),
            said,
            forget: say!(t, forget_this_network),
        }
    }

    /// Its nodes other than the one in hand, which the node menu reaches.
    pub fn other_nodes(&self) -> impl Iterator<Item = &RecentEndpoint> {
        self.nodes
            .iter()
            .filter(|node| self.in_hand.as_deref() != Some(node.url.as_str()))
    }
}

/// Whether this app keeps the networks it reaches, so that they are added, ordered and left here. One that only reads was
/// given one network by a link and keeps none.
pub fn keeps_networks() -> bool {
    !crate::contract::os().reads_only()
}

/// The actions every switcher ends its list with.
pub fn switcher_tail() -> Vec<NetworkAction> {
    match keeps_networks() {
        true => vec![NetworkAction::Add, NetworkAction::Manage],
        false => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(url: &str, network: &str, founded: u64, genesis: Option<u8>) -> RecentEndpoint {
        RecentEndpoint {
            url: url.into(),
            network: network.into(),
            founded,
            genesis: genesis.map(|byte| [byte; 32]),
            ..RecentEndpoint::default()
        }
    }

    fn session(in_hand: &str) -> SessionState {
        SessionState {
            connected: true,
            connected_rpc: in_hand.into(),
            ..SessionState::default()
        }
    }

    fn known(recent: Vec<RecentEndpoint>) -> KnownState {
        KnownState::reached(recent)
    }

    #[test]
    fn an_app_that_only_reads_offers_no_network_to_add_and_none_to_manage() {
        assert_eq!(switcher_tail(), [NetworkAction::Add, NetworkAction::Manage]);
        crate::contract::testing::reads_only_for_test(true);
        assert_eq!(switcher_tail(), []);
        crate::contract::testing::reads_only_for_test(false);
    }

    #[test]
    fn a_mark_stays_with_its_genesis_across_switches_and_nodes() {
        let mut known = known(vec![
            node("one", "same", 1, Some(1)),
            node("two", "same", 1, Some(2)),
            node("three", "same", 1, Some(1)),
        ]);
        let picture = crate::render::KeptPicture::of_shade(9);
        known
            .pictures
            .insert(Wearer::Network([1; 32]), picture.clone());
        for current in ["one", "two", "three"] {
            let rows = networks_of(&known, &session(current));
            assert_eq!(rows[0].mark, Worn::Picture(picture.clone()));
            assert_eq!(rows[1].mark, Worn::Nothing);
        }
        known.pictures.clear();
        let rows = networks_of(&known, &session("one"));
        assert!(rows.iter().all(|row| row.mark == Worn::Nothing));
    }

    #[test]
    fn a_notice_is_named_as_the_lists_name_its_network_once_there_is_another() {
        let named = |recent: Vec<RecentEndpoint>| names_beside_notices(&known(recent).networks);
        let home = node("http://a", "home", 1, Some(1));
        assert_eq!(named(vec![home.clone()]), BTreeMap::new());
        let of = |names: [(&str, &str); 2]| {
            BTreeMap::from(names.map(|(chain, name)| (chain.to_owned(), name.to_owned())))
        };
        assert_eq!(
            named(vec![home.clone(), node("http://b", "away", 2, Some(2))]),
            of([("home#01010101", "home"), ("away#02020202", "away")])
        );
        assert_eq!(
            named(vec![home.clone(), node("http://b", "home", 2, Some(2))]),
            of([
                ("home#01010101", "home#01010101"),
                ("home#02020202", "home#02020202")
            ]),
            "two of one name are not told apart"
        );
        let unsaid = node("http://b", "unsaid", 2, None);
        let named = named(vec![home, unsaid]);
        assert_eq!(named.into_values().collect::<Vec<_>>(), ["home"]);
    }

    #[test]
    fn networks_stand_in_the_rail_order_whichever_node_was_reached_last() {
        let recent = vec![
            node("http://b", "beta", 2, Some(2)),
            node("http://a", "alpha", 1, Some(1)),
        ];
        let state = session("http://b");
        let mut known = known(recent);
        let names = |known: &KnownState| -> Vec<String> {
            networks_of(known, &state)
                .into_iter()
                .map(|network| network.name)
                .collect()
        };
        assert_eq!(
            names(&known),
            ["beta", "alpha"],
            "× a new network stands last"
        );
        known.networks.reverse();
        assert_eq!(names(&known), ["alpha", "beta"]);
    }

    #[test]
    fn a_rail_tile_switches_and_opens_apart_where_the_shell_can() {
        let recent = vec![
            node("http://here", "home", 1, Some(1)),
            node("http://there", "away", 2, Some(2)),
            node("http://nowhere", "unsaid", 3, None),
        ];
        let networks = networks_of(&known(recent), &session("http://here"));
        assert!(
            networks[0].offers(Surface::Rail, true).is_empty(),
            "× the current tile offers"
        );
        assert_eq!(
            networks[1].offers(Surface::Rail, true),
            [
                NetworkAction::Switch("http://there".into()),
                NetworkAction::Apart("http://there".into()),
            ]
        );
        assert_eq!(
            networks[1].offers(Surface::Rail, false),
            [NetworkAction::Switch("http://there".into())],
            "× a shell that opens nothing apart offered it"
        );
        assert_eq!(
            networks[2].offers(Surface::Rail, true),
            [NetworkAction::Switch("http://nowhere".into())],
            "× a network with no genesis opened apart"
        );
    }

    #[test]
    fn nodes_of_one_network_share_a_row_in_the_order_they_were_reached() {
        let recent = vec![
            node("http://b1", "beta", 2, Some(2)),
            node("http://a1", "alpha", 1, Some(1)),
            node("http://b2", "beta", 2, Some(2)),
            node("http://a2", "alpha", 1, Some(1)),
        ];
        let networks = known_networks(&known(recent).networks);
        let rows: Vec<(&str, Vec<&str>)> = networks
            .iter()
            .map(|network| {
                let urls = network.nodes.iter().map(|node| node.url.as_str()).collect();
                (network.name.as_str(), urls)
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("beta", vec!["http://b1", "http://b2"]),
                ("alpha", vec!["http://a1", "http://a2"]),
            ]
        );
        assert_eq!(networks[1].genesis, Some([1; 32]));
        assert_eq!(networks[0].node(), "http://b1");
    }

    #[test]
    fn one_name_is_two_networks_when_their_genesis_differs() {
        let known = known(vec![
            node("http://x1", "testkit", 1, Some(1)),
            node("http://x3", "testkit", 1, Some(3)),
            node("http://x4", "testkit", 1, None),
            node("http://x5", "testkit", 1, Some(1)),
        ]);
        let networks = known_networks(&known.networks);
        let nodes: Vec<usize> = networks.iter().map(|network| network.nodes.len()).collect();
        assert_eq!(nodes, [2, 1, 1]);
        assert!(networks.iter().all(|network| network.shares_its_name));
    }

    #[test]
    fn a_switcher_switches_to_another_network_and_the_manager_offers_the_rest() {
        let recent = vec![
            node("http://here", "home", 1, Some(1)),
            node("http://there", "away", 2, Some(2)),
            node("http://here2", "home", 1, Some(1)),
        ];
        let networks = networks_of(&known(recent), &session("http://here"));
        let (home, away) = (&networks[0], &networks[1]);
        assert!(home.current());
        assert_eq!(home.verifying, Some(false));
        assert!(home.offers(Surface::Switcher, true).is_empty());
        assert_eq!(
            away.offers(Surface::Switcher, true),
            [NetworkAction::Switch("http://there".into())]
        );
        assert_eq!(
            away.offers(Surface::Manager, true),
            [NetworkAction::Apart("http://there".into())]
        );
        assert!(away.offers(Surface::Manager, false).is_empty());
        assert_eq!(
            away.node_offers(&away.nodes[0]),
            [NetworkAction::Switch("http://there".into())],
            "× a network's last node is forgotten by itself, and the network goes unasked"
        );
        assert_eq!(
            home.offers(Surface::Manager, true),
            [NetworkAction::Verify(true)]
        );
        assert!(
            home.node_offers(&home.nodes[0]).is_empty(),
            "× the node in hand is forgotten under the app"
        );
        assert_eq!(
            home.node_offers(&home.nodes[1]),
            [
                NetworkAction::Switch("http://here2".into()),
                NetworkAction::Forget("http://here2".into()),
            ]
        );
        let others: Vec<&str> = home.other_nodes().map(|node| node.url.as_str()).collect();
        assert_eq!(others, ["http://here2"]);
    }

    #[test]
    fn a_network_without_a_genesis_does_not_open_apart_and_a_node_not_answering_offers_no_verify() {
        let recent = vec![
            node("http://here", "home", 1, Some(1)),
            node("http://there", "away", 2, None),
        ];
        let mut state = session("http://here");
        state.connected = false;
        let networks = networks_of(&known(recent), &state);
        assert_eq!(networks[0].verifying, None);
        assert!(networks[0].offers(Surface::Manager, true).is_empty());
        assert!(networks[1].offers(Surface::Manager, true).is_empty());
    }

    #[test]
    fn a_name_one_row_carries_is_its_label_and_a_shared_name_names_each_chain() {
        let recent = vec![
            node("http://here", "home", 1, Some(1)),
            node("http://a", "twin", 1, Some(3)),
            node("http://b", "twin", 2, Some(2)),
            node("http://c", "twin", 3, None),
            node("http://d", "", 0, None),
        ];
        let networks = known_networks(&known(recent).networks);
        assert_eq!(networks[0].label(), "home");
        assert_eq!(networks[4].label(), "d");
        assert_eq!(networks[0].chain_told_apart(), None);
        let first = networks[1].chain().unwrap();
        assert_eq!(networks[1].label(), first);
        assert_eq!(networks[1].chain_told_apart(), Some(first));
        assert_ne!(networks[1].label(), networks[2].label());
        assert_eq!(networks[3].label(), "twin · c");
        assert_eq!(networks[3].chain_told_apart(), None);
    }

    #[test]
    fn a_chain_is_reached_at_its_networks_most_recent_node() {
        let networks = known(vec![
            node("http://unsaid", "alpha", 1, None),
            node("http://a2", "alpha", 1, Some(1)),
            node("http://a1", "alpha", 1, Some(1)),
        ])
        .networks;
        let chain = crate::runtime::chain_named("alpha", &[1; 32]);
        assert_eq!(
            node_of_chain(&networks, &chain).as_deref(),
            Some("http://a2")
        );
        assert_eq!(node_of_chain(&networks, "elsewhere"), None);
        assert_eq!(chain_of_node(&networks, "http://a1"), Some(chain));
        assert_eq!(chain_of_node(&networks, "http://unsaid"), None);
        assert_eq!(chain_of_node(&networks, "http://elsewhere"), None);
    }
}
