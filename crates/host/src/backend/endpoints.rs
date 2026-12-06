//! The node addresses this device connected to, most recent first, kept in prefs.json with the
//! network each reported until one is forgotten. What an address is: `noded_client::endpoint`.

use noded_client::endpoint::host_of;

use super::prefs::{edit_prefs, read_prefs};

/// A node URL this device connected to, and the network name it reported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentEndpoint {
    pub url: String,
    pub network: String,
    /// The network's founding time, which tells two chains with one name
    /// apart.
    pub founded: u64,
    /// This node's chain is not the one this device first met under its
    /// name ([`Keyring::other_chain`](noded_client::keyring::Keyring::other_chain)).
    pub other_chain: bool,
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

    /// How a list names this node: its network and host, and — when two
    /// chains share the name — which one is the other chain. Two rows
    /// never read the same: the list holds one row per URL.
    pub fn label(&self) -> String {
        match self.other_chain {
            false => format!("{} · {}", self.network, self.host()),
            true => format!("{} · {} · different network", self.network, self.host()),
        }
    }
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
        other_chain: value["other_chain"].as_bool().unwrap_or_default(),
        genesis: value["genesis"].as_str().and_then(genesis_of),
        signed_in: value["signed_in"].as_bool().unwrap_or_default(),
    })
}

fn genesis_of(text: &str) -> Option<[u8; 32]> {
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
    edit_prefs(|prefs| {
        let mut recent = endpoints_of(prefs);
        change(&mut recent);
        prefs["endpoints"] = serde_json::Value::Array(entries_of(&recent));
    });
}

fn entries_of(recent: &[RecentEndpoint]) -> Vec<serde_json::Value> {
    recent
        .iter()
        .map(|entry| {
            serde_json::json!({
                "url": entry.url,
                "network": entry.network,
                "founded": entry.founded,
                "other_chain": entry.other_chain,
                "genesis": entry.genesis.map(|genesis| noded_client::hex::hex_encode(&genesis)),
                "signed_in": entry.signed_in,
            })
        })
        .collect()
}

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
    fn recent_rows_name_the_host_and_mark_the_other_chain() {
        let row = |url: &str, other_chain| RecentEndpoint {
            url: url.into(),
            network: "testkit".into(),
            founded: 1,
            other_chain,
            ..RecentEndpoint::default()
        };
        assert_eq!(
            row("http://127.0.0.1:36817", false).label(),
            "testkit · 127.0.0.1:36817"
        );
        assert_eq!(
            row("http://127.0.0.1:34329", true).label(),
            "testkit · 127.0.0.1:34329 · different network"
        );
        let saved = serde_json::json!({"url": "http://c", "network": "testkit", "founded": 9, "other_chain": true});
        assert_eq!(endpoint_of_json(&saved).unwrap(), {
            let mut c = row("http://c", true);
            c.founded = 9;
            c
        });
    }

    #[test]
    fn a_saved_node_keeps_its_genesis_and_whether_this_device_signed_in() {
        let entry = RecentEndpoint {
            url: "http://d".into(),
            network: "testkit".into(),
            founded: 3,
            genesis: Some([7; 32]),
            signed_in: true,
            ..RecentEndpoint::default()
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
