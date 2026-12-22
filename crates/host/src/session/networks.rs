//! The networks this device knows, one row each: the Recent list grouped by network, the node in
//! hand marked, and what a switcher or the manager offers on each row. Every shell draws these rows
//! and hands what is picked, as a `NetworkAction`, to its one handler.

use super::{KnownState, SessionState};
use crate::backend::{NetworkPlace, RecentEndpoint};

/// One network this device reached, with its nodes most recent first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownNetwork {
    /// The name its nodes report.
    pub name: String,
    /// Its founding time, which tells two chains with one name apart.
    pub founded: u64,
    /// Its genesis, once one of its nodes reported it.
    pub genesis: Option<[u8; 32]>,
    pub mark: Option<crate::runtime::pictures::NetworkMark>,
    /// Another network this device knows carries the same name.
    pub shares_its_name: bool,
    /// Its nodes, most recent first; never empty.
    pub nodes: Vec<RecentEndpoint>,
    /// The node of it in hand, when one is.
    pub in_hand: Option<String>,
    /// Whether the node in hand verifies everything, when it is this network's and answers.
    pub verifying: Option<bool>,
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
    /// Take this node off the list.
    Forget(String),
    /// Verify everything on the node in hand, or stop.
    Verify(bool),
}

/// Where rows are drawn: a switcher only switches, the rail's tile menu switches and opens apart,
/// the manager does everything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Switcher,
    /// The menu a tile of the desktop's network rail opens.
    Rail,
    /// Settings › Networks, the phone's settings.
    Manager,
}

/// The networks `recent` names, in the order their newest node was reached. Nodes share a row
/// when they report one name and founding time, unless both reported a genesis and the two differ;
/// a row shares its name when another row carries it.
pub fn known_networks(recent: &[RecentEndpoint]) -> Vec<KnownNetwork> {
    let mut networks: Vec<KnownNetwork> = Vec::new();
    for node in recent {
        match networks.iter_mut().find(|network| network.holds(node)) {
            Some(network) => {
                network.genesis = network.genesis.or(node.genesis);
                network.nodes.push(node.clone());
            }
            None => networks.push(KnownNetwork {
                name: node.network.clone(),
                founded: node.founded,
                genesis: node.genesis,
                mark: None,
                shares_its_name: false,
                nodes: vec![node.clone()],
                in_hand: None,
                verifying: None,
            }),
        }
    }
    let names: Vec<String> = networks
        .iter()
        .map(|network| network.name.clone())
        .collect();
    for network in &mut networks {
        let rows_named_so = names.iter().filter(|name| **name == network.name).count();
        network.shares_its_name = rows_named_so > 1;
    }
    networks
}

/// The networks `known` lists in the order they stand on the rail, the session's node in hand and
/// its verification marked on its row.
pub fn networks_of(known: &KnownState, state: &SessionState) -> Vec<KnownNetwork> {
    let mut networks = known_networks(&known.recent_endpoints);
    for network in &mut networks {
        network.mark = network
            .genesis
            .and_then(|key| known.marks.get(&key))
            .cloned();
        let holds_the_node_in_hand = network
            .nodes
            .iter()
            .any(|node| node.url == state.connected_rpc);
        if holds_the_node_in_hand {
            network.in_hand = Some(state.connected_rpc.clone());
            network.verifying = state.connected.then_some(state.verify_everything);
        }
    }
    let order = &known.network_order;
    networks.sort_by_key(|network| {
        let place = network.place();
        (order.iter())
            .position(|placed| placed.is(&place))
            .unwrap_or(order.len())
    });
    networks
}

/// The node a path that wants one node of `chain` reaches: that network's most recent.
pub fn node_of_chain(recent: &[RecentEndpoint], chain: &str) -> Option<String> {
    nodes_of_chain(recent, chain).into_iter().next()
}

pub fn nodes_of_chain(recent: &[RecentEndpoint], chain: &str) -> Vec<String> {
    let network = (known_networks(recent).into_iter())
        .find(|network| network.chain().as_deref() == Some(chain));
    network.map_or_else(Vec::new, |network| {
        network.nodes.into_iter().map(|node| node.url).collect()
    })
}

/// The chain id of the network `url` is a node of, whichever of its nodes reported the genesis.
pub fn chain_of_node(recent: &[RecentEndpoint], url: &str) -> Option<String> {
    known_networks(recent)
        .into_iter()
        .find(|network| network.nodes.iter().any(|node| node.url == url))
        .and_then(|network| network.chain())
}

impl KnownNetwork {
    fn holds(&self, node: &RecentEndpoint) -> bool {
        self.place().holds(node)
    }

    /// Its place on the rail: the name, founding and genesis that tell it apart.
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

    /// The chain id `duck://` links name it by, once its genesis is known.
    pub fn chain(&self) -> Option<String> {
        let genesis = self.genesis?;
        ducklink::ChainId::of(&self.name, &genesis).map(|chain| chain.to_string())
    }

    /// How a list names it: its name, or which chain it is when another row shares the name.
    pub fn label(&self) -> String {
        match (self.shares_its_name, self.chain()) {
            (false, _) => self.name.clone(),
            (true, Some(chain)) => chain,
            (true, None) => format!("{} · {}", self.name, self.node_in_use().host()),
        }
    }

    /// The chain id that tells it apart from another row of its name, when one shares it.
    pub fn chain_told_apart(&self) -> Option<String> {
        self.shares_its_name.then(|| self.chain()).flatten()
    }

    /// What its row offers on `surface`. `separable` says the shell opens a network apart.
    pub fn offers(&self, surface: Surface, separable: bool) -> Vec<NetworkAction> {
        let switch = (!self.current()).then(|| NetworkAction::Switch(self.node().to_owned()));
        let opens_apart = separable && !self.current() && self.chain().is_some();
        let apart = opens_apart.then(|| NetworkAction::Apart(self.node().to_owned()));
        match surface {
            Surface::Switcher => switch.into_iter().collect(),
            Surface::Rail => switch.into_iter().chain(apart).collect(),
            Surface::Manager => switch
                .into_iter()
                .chain(apart)
                .chain(self.verifying.map(|on| NetworkAction::Verify(!on)))
                .collect(),
        }
    }

    /// What the manager offers on one of its nodes: reaching it unless it is in hand, forgetting it.
    pub fn node_offers(&self, node: &RecentEndpoint) -> Vec<NetworkAction> {
        let in_hand = self.in_hand.as_deref() == Some(node.url.as_str());
        (!in_hand)
            .then(|| NetworkAction::Switch(node.url.clone()))
            .into_iter()
            .chain(std::iter::once(NetworkAction::Forget(node.url.clone())))
            .collect()
    }

    /// Its nodes other than the one in hand, which the node menu reaches.
    pub fn other_nodes(&self) -> impl Iterator<Item = &RecentEndpoint> {
        self.nodes
            .iter()
            .filter(|node| self.in_hand.as_deref() != Some(node.url.as_str()))
    }
}

/// The actions every switcher ends its list with.
pub const SWITCHER_TAIL: [NetworkAction; 2] = [NetworkAction::Add, NetworkAction::Manage];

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
        KnownState {
            recent_endpoints: recent,
            network_order: Vec::new(),
            ..KnownState::default()
        }
    }

    #[test]
    fn a_mark_stays_with_its_genesis_across_switches_and_nodes() {
        let mut known = known(vec![
            node("one", "same", 1, Some(1)),
            node("two", "same", 1, Some(2)),
            node("three", "same", 1, Some(1)),
        ]);
        let picture = crate::runtime::pictures::NetworkMark {
            digest: [9; 32],
            network: std::sync::Weak::new(),
        };
        known.marks.insert([1; 32], picture.clone());
        for current in ["one", "two", "three"] {
            let rows = networks_of(&known, &session(current));
            assert_eq!(rows[0].mark.as_ref(), Some(&picture));
            assert!(rows[1].mark.is_none());
        }
        known.marks.clear();
        let rows = networks_of(&known, &session("one"));
        assert!(rows.iter().all(|row| row.mark.is_none()));
    }

    #[test]
    fn networks_stand_in_the_rail_order_whichever_node_was_reached_last() {
        let recent = vec![
            node("http://b", "beta", 2, Some(2)),
            node("http://a", "alpha", 1, None),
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
            "× with no order kept, the list's"
        );
        known.network_order = vec![
            NetworkPlace {
                network: "alpha".into(),
                founded: 1,
                genesis: Some([1; 32]),
            },
            NetworkPlace {
                network: "beta".into(),
                founded: 2,
                genesis: None,
            },
        ];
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
        let recent = [
            node("http://b1", "beta", 2, Some(2)),
            node("http://a1", "alpha", 1, None),
            node("http://b2", "beta", 2, None),
            node("http://a2", "alpha", 1, Some(1)),
        ];
        let networks = known_networks(&recent);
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
    fn one_name_is_two_networks_when_founded_or_genesis_differ() {
        let recent = [
            node("http://x1", "testkit", 1, Some(1)),
            node("http://x2", "testkit", 2, Some(1)),
            node("http://x3", "testkit", 1, Some(3)),
            node("http://x4", "testkit", 1, None),
        ];
        let networks = known_networks(&recent);
        let nodes: Vec<usize> = networks.iter().map(|network| network.nodes.len()).collect();
        assert_eq!(nodes, [2, 1, 1]);
        assert_eq!(networks[0].nodes[1].url, "http://x4");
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
            [
                NetworkAction::Switch("http://there".into()),
                NetworkAction::Apart("http://there".into()),
            ]
        );
        assert_eq!(
            away.offers(Surface::Manager, false),
            [NetworkAction::Switch("http://there".into())]
        );
        assert_eq!(
            home.offers(Surface::Manager, true),
            [NetworkAction::Verify(true)]
        );
        assert_eq!(
            home.node_offers(&home.nodes[0]),
            [NetworkAction::Forget("http://here".into())]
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
        assert_eq!(
            networks[1].offers(Surface::Manager, true),
            [NetworkAction::Switch("http://there".into())]
        );
    }

    #[test]
    fn a_name_one_row_carries_is_its_label_and_a_shared_name_names_each_chain() {
        let recent = [
            node("http://here", "home", 1, Some(1)),
            node("http://a", "twin", 1, Some(1)),
            node("http://b", "twin", 2, Some(2)),
            node("http://c", "twin", 3, None),
        ];
        let networks = known_networks(&recent);
        assert_eq!(networks[0].label(), "home");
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
        let recent = [
            node("http://a2", "alpha", 1, None),
            node("http://a1", "alpha", 1, Some(1)),
        ];
        let chain = known_networks(&recent)[0].chain().unwrap();
        assert_eq!(node_of_chain(&recent, &chain).as_deref(), Some("http://a2"));
        assert_eq!(node_of_chain(&recent, "elsewhere"), None);
    }

    #[test]
    fn a_node_without_a_genesis_has_the_chain_its_network_reported() {
        let recent = [
            node("http://a2", "alpha", 1, None),
            node("http://a1", "alpha", 1, Some(1)),
            node("http://b", "beta", 2, None),
        ];
        let chain = known_networks(&recent)[0].chain();
        assert!(chain.is_some());
        assert_eq!(chain_of_node(&recent, "http://a2"), chain);
        assert_eq!(chain_of_node(&recent, "http://b"), None);
        assert_eq!(chain_of_node(&recent, "http://elsewhere"), None);
    }
}
