//! The node addresses this device connected to, most recent first, kept in prefs.json with the
//! network each reported until one is forgotten, and the order those networks stand in on the rail.
//! What an address is: `noded_client::endpoint`.

use noded_client::endpoint::host_of;

use super::prefs::{edit_prefs, read_prefs};

pub(crate) fn network_marks() -> std::collections::BTreeMap<[u8; 32], [u8; 32]> {
    marks_in(&read_prefs().unwrap_or_default())
}

fn marks_in(prefs: &serde_json::Value) -> std::collections::BTreeMap<[u8; 32], [u8; 32]> {
    prefs["network_marks"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| Some((digest(key)?, digest(value.as_str()?)?)))
        .collect()
}

pub(crate) fn note_mark(genesis: &[u8; 32], picture: Option<[u8; 32]>) {
    edit_prefs(|prefs| put_mark(prefs, genesis, picture));
}

fn put_mark(prefs: &mut serde_json::Value, genesis: &[u8; 32], picture: Option<[u8; 32]>) {
    let key = noded_client::hex::hex_encode(genesis);
    match picture {
        Some(digest) => {
            prefs["network_marks"][key] = noded_client::hex::hex_encode(&digest).into();
        }
        None => {
            if let Some(marks) = prefs["network_marks"].as_object_mut() {
                marks.remove(&key);
            }
        }
    }
}

/// A node URL this device connected to, and the network name it reported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentEndpoint {
    pub url: String,
    pub network: String,
    /// The network's founding time, which tells two chains with one name
    /// apart.
    pub founded: u64,
    pub genesis: Option<[u8; 32]>,
    pub signed_in: bool,
}

impl RecentEndpoint {
    /// The node's host and port — the URL without its scheme.
    pub fn host(&self) -> &str {
        host_of(&self.url)
    }

    /// The network's name.
    pub fn name(&self) -> String {
        self.network.clone()
    }

    /// How a list names this node: its network and host. Two rows never
    /// read the same: the list holds one row per URL.
    pub fn label(&self) -> String {
        format!("{} · {}", self.network, self.host())
    }
}

/// One network's place on the rail: the name, founding and genesis that tell it from another.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetworkPlace {
    pub network: String,
    pub founded: u64,
    pub genesis: Option<[u8; 32]>,
}

impl NetworkPlace {
    fn of(node: &RecentEndpoint) -> Self {
        Self {
            network: node.network.clone(),
            founded: node.founded,
            genesis: node.genesis,
        }
    }

    /// `other` is this network: one name and founding, unless both carry a genesis and they differ.
    pub fn is(&self, other: &NetworkPlace) -> bool {
        let same_name = self.network == other.network && self.founded == other.founded;
        let genesis_differs = matches!(
            (self.genesis, other.genesis),
            (Some(ours), Some(theirs)) if ours != theirs
        );
        same_name && !genesis_differs
    }

    /// `node` is a node of this network.
    pub fn holds(&self, node: &RecentEndpoint) -> bool {
        self.is(&Self::of(node))
    }
}

/// The networks this device knows, in the order they stand on the rail.
pub fn network_order() -> Vec<NetworkPlace> {
    order_in(&read_prefs().unwrap_or_default())
}

/// The network `node` is of moves to stand before the network at place `before` on the rail, as it
/// stands now; at the end when `before` is past the last.
pub fn move_network(node: &str, before: usize) {
    edit_prefs(|prefs| moved(prefs, node, before));
}

fn moved(prefs: &mut serde_json::Value, node: &str, before: usize) {
    let recent = endpoints_of(prefs);
    let mut order = placed(order_in(prefs), &recent);
    let held = recent.iter().find(|known| known.url == node);
    let from = held.and_then(|node| order.iter().position(|place| place.holds(node)));
    if let Some(from) = from {
        let place = order.remove(from);
        let to = match from < before {
            true => before - 1,
            false => before,
        };
        order.insert(to.min(order.len()), place);
    }
    prefs["network_order"] = serde_json::Value::Array(order.iter().map(place_entry).collect());
}

/// The stored order, or before one was ever stored, the networks in the order the list names them.
fn order_in(prefs: &serde_json::Value) -> Vec<NetworkPlace> {
    match prefs["network_order"].as_array() {
        Some(list) => list.iter().filter_map(place_of_json).collect(),
        None => placed(Vec::new(), &endpoints_of(prefs)),
    }
}

/// `order` kept for the networks `recent` still holds, each genesis learned, and a place at its
/// end for each network of `recent` it has none for.
fn placed(order: Vec<NetworkPlace>, recent: &[RecentEndpoint]) -> Vec<NetworkPlace> {
    let mut kept: Vec<NetworkPlace> = order
        .into_iter()
        .filter(|place| recent.iter().any(|node| place.holds(node)))
        .collect();
    for node in recent {
        match kept.iter_mut().find(|place| place.holds(node)) {
            Some(place) => place.genesis = place.genesis.or(node.genesis),
            None => kept.push(NetworkPlace::of(node)),
        }
    }
    kept
}

fn place_of_json(value: &serde_json::Value) -> Option<NetworkPlace> {
    Some(NetworkPlace {
        network: value.get("network")?.as_str()?.to_owned(),
        founded: value["founded"].as_u64().unwrap_or_default(),
        genesis: value["genesis"].as_str().and_then(digest),
    })
}

fn place_entry(place: &NetworkPlace) -> serde_json::Value {
    serde_json::json!({
        "network": place.network,
        "founded": place.founded,
        "genesis": place.genesis.map(|genesis| noded_client::hex::hex_encode(&genesis)),
    })
}

/// Node URLs this device connected to, most recent first. An entry that
/// does not read as `{"url", "network", ..}` is dropped; the rest stand.
pub fn recent_endpoints() -> Vec<RecentEndpoint> {
    endpoints_of(&read_prefs().unwrap_or_default())
}

/// The node URLs another prefs file names, most recent first.
pub fn endpoints_in(prefs: &serde_json::Value) -> Vec<RecentEndpoint> {
    endpoints_of(prefs)
}

/// `more` after the URLs this device already knows, each URL once.
pub fn add_endpoints(more: Vec<RecentEndpoint>) {
    edit_endpoints(|recent| {
        for entry in more {
            if !recent.iter().any(|known| known.url == entry.url) {
                recent.push(entry);
            }
        }
    });
}

fn endpoints_of(prefs: &serde_json::Value) -> Vec<RecentEndpoint> {
    prefs["endpoints"]
        .as_array()
        .map(|list| list.iter().filter_map(endpoint_of_json).collect())
        .unwrap_or_default()
}

fn endpoint_of_json(value: &serde_json::Value) -> Option<RecentEndpoint> {
    Some(RecentEndpoint {
        url: value.get("url")?.as_str()?.to_owned(),
        network: value.get("network")?.as_str()?.to_owned(),
        founded: value["founded"].as_u64().unwrap_or_default(),
        genesis: value["genesis"].as_str().and_then(digest),
        signed_in: value["signed_in"].as_bool().unwrap_or_default(),
    })
}

fn digest(text: &str) -> Option<[u8; 32]> {
    noded_client::hex::hex_decode(text).ok()?.try_into().ok()
}

/// Moves `entry` to the front: its URL, with the network it just reported.
pub fn note_endpoint(entry: RecentEndpoint) {
    edit_endpoints(|recent| note(recent, entry));
}

fn note(recent: &mut Vec<RecentEndpoint>, mut entry: RecentEndpoint) {
    entry.signed_in |= recent.iter().any(|known| {
        known.url == entry.url
            && known.network == entry.network
            && known.founded == entry.founded
            && known.signed_in
    });
    recent.retain(|known| known.url != entry.url);
    recent.insert(0, entry);
}

pub fn note_signed_in(url: &str, signed_in: bool) {
    let moved = recent_endpoints()
        .iter()
        .any(|known| known.url == url && known.signed_in != signed_in);
    if moved {
        edit_endpoints(|recent| {
            for known in recent.iter_mut().filter(|known| known.url == url) {
                known.signed_in = signed_in;
            }
        });
    }
}

/// Drops `endpoint` from the recent list — the row's Forget button.
pub fn forget_endpoint(endpoint: &str) {
    edit_endpoints(|recent| recent.retain(|known| known.url != endpoint));
}

fn edit_endpoints(change: impl FnOnce(&mut Vec<RecentEndpoint>)) {
    edit_prefs(|prefs| edit_known(prefs, change));
}

fn edit_known(prefs: &mut serde_json::Value, change: impl FnOnce(&mut Vec<RecentEndpoint>)) {
    let order = order_in(prefs);
    let mut recent = endpoints_of(prefs);
    change(&mut recent);
    #[cfg(feature = "reach")]
    {
        let urls: Vec<String> = recent.iter().map(|node| node.url.clone()).collect();
        super::access::keep_only(prefs, &urls);
    }
    if let Some(marks) = prefs["network_marks"].as_object_mut() {
        let kept: std::collections::BTreeSet<_> =
            recent.iter().filter_map(|node| node.genesis).collect();
        marks.retain(|key, _| digest(key).is_some_and(|id| kept.contains(&id)));
    }
    let order = placed(order, &recent);
    prefs["network_order"] = serde_json::Value::Array(order.iter().map(place_entry).collect());
    prefs["endpoints"] = serde_json::Value::Array(entries_of(&recent));
}

fn entries_of(recent: &[RecentEndpoint]) -> Vec<serde_json::Value> {
    recent
        .iter()
        .map(|entry| {
            serde_json::json!({
                "url": entry.url,
                "network": entry.network,
                "founded": entry.founded,
                "genesis": entry.genesis.map(|genesis| noded_client::hex::hex_encode(&genesis)),
                "signed_in": entry.signed_in,
            })
        })
        .collect()
}

#[cfg(test)]
mod mark_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreadable_recent_entry_is_dropped_and_the_rest_kept() {
        let list = serde_json::json!([
            "http://a",
            {"url": "http://b"},
            7,
            {"network": "testkit"},
            {"url": "http://c", "network": "testkit"},
        ]);
        let parsed: Vec<_> = list
            .as_array()
            .unwrap()
            .iter()
            .filter_map(endpoint_of_json)
            .collect();
        assert_eq!(
            parsed,
            [RecentEndpoint {
                url: "http://c".into(),
                network: "testkit".into(),
                ..RecentEndpoint::default()
            }]
        );
    }

    fn reached(url: &str, network: &str, founded: u64) -> RecentEndpoint {
        RecentEndpoint {
            url: url.into(),
            network: network.into(),
            founded,
            ..RecentEndpoint::default()
        }
    }

    fn rail(prefs: &serde_json::Value) -> Vec<String> {
        order_in(prefs)
            .into_iter()
            .map(|place| place.network)
            .collect()
    }

    #[test]
    fn the_rail_takes_the_list_order_once_and_reaching_a_node_moves_no_network() {
        let mut prefs = serde_json::json!({});
        edit_known(&mut prefs, |recent| {
            note(recent, reached("http://b", "beta", 2));
            note(recent, reached("http://a", "alpha", 1));
        });
        prefs.as_object_mut().unwrap().remove("network_order");
        assert_eq!(
            rail(&prefs),
            ["alpha", "beta"],
            "× before any order is kept, the list's"
        );
        edit_known(&mut prefs, |recent| {
            note(recent, reached("http://b", "beta", 2))
        });
        assert_eq!(rail(&prefs), ["alpha", "beta"], "× reaching beta moved it");
        assert_eq!(
            endpoints_of(&prefs)[0].url,
            "http://b",
            "× the node list keeps recency"
        );
    }

    #[test]
    fn a_new_network_stands_last_and_a_forgotten_one_leaves_the_rail() {
        let mut prefs = serde_json::json!({});
        edit_known(&mut prefs, |recent| {
            note(recent, reached("http://a", "alpha", 1))
        });
        edit_known(&mut prefs, |recent| {
            note(recent, reached("http://b", "beta", 2))
        });
        edit_known(&mut prefs, |recent| {
            note(recent, reached("http://a2", "alpha", 1))
        });
        assert_eq!(
            rail(&prefs),
            ["alpha", "beta"],
            "× a second node made a second place"
        );
        edit_known(&mut prefs, |recent| {
            recent.retain(|known| !known.url.starts_with("http://a"))
        });
        assert_eq!(
            rail(&prefs),
            ["beta"],
            "× a network with no node left kept its place"
        );
    }

    #[test]
    fn a_network_moved_on_the_rail_keeps_its_place_and_learns_its_genesis() {
        let mut prefs = serde_json::json!({});
        for (url, network, founded) in [
            ("http://a", "alpha", 1),
            ("http://b", "beta", 2),
            ("http://c", "gamma", 3),
        ] {
            edit_known(&mut prefs, |recent| {
                note(recent, reached(url, network, founded))
            });
        }
        moved(&mut prefs, "http://c", 0);
        assert_eq!(rail(&prefs), ["gamma", "alpha", "beta"]);
        moved(&mut prefs, "http://c", 2);
        assert_eq!(
            rail(&prefs),
            ["alpha", "gamma", "beta"],
            "× dropped down before beta, it did not stand before beta"
        );
        moved(&mut prefs, "http://c", 9);
        assert_eq!(
            rail(&prefs),
            ["alpha", "beta", "gamma"],
            "× past the end is not the last place"
        );
        moved(&mut prefs, "http://a", 1);
        assert_eq!(
            rail(&prefs),
            ["alpha", "beta", "gamma"],
            "× dropped before the tile under it, it moved"
        );
        let with_genesis = RecentEndpoint {
            genesis: Some([7; 32]),
            ..reached("http://b", "beta", 2)
        };
        edit_known(&mut prefs, |recent| note(recent, with_genesis));
        assert_eq!(
            rail(&prefs),
            ["alpha", "beta", "gamma"],
            "× reaching beta again moved it"
        );
        assert_eq!(
            order_in(&prefs)[1].genesis,
            Some([7; 32]),
            "× the genesis was not learned"
        );
    }

    #[test]
    fn noting_an_endpoint_moves_it_to_the_front_and_dedupes() {
        let entry = |url: &str, network: &str| RecentEndpoint {
            url: url.into(),
            network: network.into(),
            ..RecentEndpoint::default()
        };
        let mut recent = vec![entry("http://a", "x")];
        note(&mut recent, entry("http://b", "testkit"));
        note(&mut recent, entry("http://a", "renamed"));
        assert_eq!(
            recent.iter().map(|e| e.url.as_str()).collect::<Vec<_>>(),
            ["http://a", "http://b"]
        );
        assert_eq!(recent[0].network, "renamed");
    }

    #[test]
    fn every_node_reached_stays_listed_until_forgotten() {
        let mut recent = Vec::new();
        for at in 0..12 {
            note(
                &mut recent,
                RecentEndpoint {
                    url: format!("http://node{at}"),
                    network: "testkit".into(),
                    ..RecentEndpoint::default()
                },
            );
        }
        assert_eq!(recent.len(), 12);
        assert_eq!(recent[11].url, "http://node0");
    }

    #[test]
    fn recent_rows_name_their_network_and_host() {
        let row = RecentEndpoint {
            url: "http://127.0.0.1:36817".into(),
            network: "testkit".into(),
            founded: 1,
            ..RecentEndpoint::default()
        };
        assert_eq!(row.label(), "testkit · 127.0.0.1:36817");
        let saved = serde_json::json!({"url": "http://c", "network": "testkit", "founded": 9, "other_chain": true});
        assert_eq!(
            endpoint_of_json(&saved).unwrap(),
            RecentEndpoint {
                url: "http://c".into(),
                network: "testkit".into(),
                founded: 9,
                ..RecentEndpoint::default()
            }
        );
    }

    #[test]
    fn a_saved_node_keeps_its_genesis_and_whether_this_device_signed_in() {
        let entry = RecentEndpoint {
            url: "http://d".into(),
            network: "testkit".into(),
            founded: 3,
            genesis: Some([7; 32]),
            signed_in: true,
        };
        let saved = entries_of(std::slice::from_ref(&entry));
        assert_eq!(endpoint_of_json(&saved[0]).as_ref(), Some(&entry));
        let mut recent = vec![entry.clone()];
        let again = RecentEndpoint {
            signed_in: false,
            ..entry.clone()
        };
        note(&mut recent, again);
        assert!(
            recent[0].signed_in,
            "a reconnect forgot this device's account"
        );
        let refounded = RecentEndpoint {
            founded: 4,
            signed_in: false,
            ..entry
        };
        note(&mut recent, refounded);
        assert!(
            !recent[0].signed_in,
            "another chain kept the last one's account"
        );
    }
}
