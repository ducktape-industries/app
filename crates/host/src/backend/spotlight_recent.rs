//! What Spotlight ran on each network, kept in prefs.json (`spotlight_recent`): its empty
//! input lists those rows first, and its ranking breaks ties by them.

use super::prefs::{edit_prefs, read_prefs};

const ROWS_PER_NETWORK: usize = 10;
const NETWORKS: usize = 8;

/// A row Spotlight ran, by its key, and how many times it ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentRow {
    pub key: String,
    pub count: u64,
}

/// One network's rows, the most recently run first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkRecent {
    pub chain: String,
    pub rows: Vec<RecentRow>,
}

/// Every network's rows, the network Spotlight ran something on last first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpotlightRecent {
    pub networks: Vec<NetworkRecent>,
}

impl SpotlightRecent {
    pub fn of(&self, chain: &str) -> &[RecentRow] {
        self.networks
            .iter()
            .find(|network| network.chain == chain)
            .map_or(&[], |network| network.rows.as_slice())
    }

    pub fn noted(&self, chain: &str, key: &str) -> Self {
        let mut networks = self.networks.clone();
        let mut rows = match networks.iter().position(|network| network.chain == chain) {
            Some(at) => networks.remove(at).rows,
            None => Vec::new(),
        };
        let count = match rows.iter().position(|row| row.key == key) {
            Some(at) => rows.remove(at).count + 1,
            None => 1,
        };
        rows.insert(
            0,
            RecentRow {
                key: key.to_owned(),
                count,
            },
        );
        rows.truncate(ROWS_PER_NETWORK);
        networks.insert(
            0,
            NetworkRecent {
                chain: chain.to_owned(),
                rows,
            },
        );
        networks.truncate(NETWORKS);
        Self { networks }
    }
}

pub fn load_spotlight_recent() -> SpotlightRecent {
    recent_of(&read_prefs().unwrap_or_default())
}

pub fn save_spotlight_recent(recent: &SpotlightRecent) -> bool {
    edit_prefs(|prefs| prefs["spotlight_recent"] = json_of(recent))
}

fn recent_of(prefs: &serde_json::Value) -> SpotlightRecent {
    let networks = prefs["spotlight_recent"]
        .as_array()
        .map(|list| list.iter().filter_map(network_of_json).collect())
        .unwrap_or_default();
    SpotlightRecent { networks }
}

fn network_of_json(value: &serde_json::Value) -> Option<NetworkRecent> {
    Some(NetworkRecent {
        chain: value.get("chain")?.as_str()?.to_owned(),
        rows: (value.get("rows")?.as_array()?.iter())
            .filter_map(row_of_json)
            .collect(),
    })
}

fn row_of_json(value: &serde_json::Value) -> Option<RecentRow> {
    Some(RecentRow {
        key: value.get("key")?.as_str()?.to_owned(),
        count: value.get("count")?.as_u64()?,
    })
}

fn json_of(recent: &SpotlightRecent) -> serde_json::Value {
    let row = |row: &RecentRow| serde_json::json!({"key": row.key, "count": row.count});
    let network = |network: &NetworkRecent| {
        serde_json::json!({
            "chain": network.chain,
            "rows": network.rows.iter().map(row).collect::<Vec<_>>(),
        })
    };
    serde_json::Value::Array(recent.networks.iter().map(network).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(recent: &SpotlightRecent, chain: &str) -> Vec<String> {
        recent.of(chain).iter().map(|row| row.key.clone()).collect()
    }

    #[test]
    fn a_row_run_again_moves_to_the_front_and_counts_once_more() {
        let recent = SpotlightRecent::default()
            .noted("a", "program/chat")
            .noted("a", "settings")
            .noted("a", "program/chat");
        assert_eq!(keys(&recent, "a"), ["program/chat", "settings"]);
        assert_eq!(recent.of("a")[0].count, 2);
        assert_eq!(recent.of("a")[1].count, 1);
    }

    #[test]
    fn a_network_keeps_ten_rows_and_the_record_keeps_eight_networks() {
        let mut recent = SpotlightRecent::default();
        for nth in 0..12 {
            recent = recent.noted("a", &format!("row/{nth}"));
        }
        assert_eq!(recent.of("a").len(), 10);
        assert_eq!(recent.of("a")[0].key, "row/11");
        assert_eq!(recent.of("a")[9].key, "row/2");
        for nth in 0..9 {
            recent = recent.noted(&format!("chain/{nth}"), "settings");
        }
        assert_eq!(recent.networks.len(), 8);
        assert!(
            recent.of("a").is_empty(),
            "the network used longest ago went"
        );
        assert_eq!(keys(&recent, "chain/8"), ["settings"]);
    }

    #[test]
    fn running_on_another_network_keeps_the_first_networks_rows() {
        let recent = SpotlightRecent::default()
            .noted("a", "duck://a/page/1")
            .noted("b", "program/forge");
        assert_eq!(keys(&recent, "a"), ["duck://a/page/1"]);
        assert_eq!(keys(&recent, "b"), ["program/forge"]);
        assert_eq!(recent.networks[0].chain, "b");
    }

    #[test]
    fn the_record_reads_back_as_saved_and_an_unreadable_entry_is_dropped() {
        let recent = SpotlightRecent::default()
            .noted("spotlight-a", "settings")
            .noted("spotlight-a", "program/chat");
        assert!(save_spotlight_recent(&recent));
        assert_eq!(load_spotlight_recent(), recent);
        let prefs = serde_json::json!({"spotlight_recent": [
            {"chain": "x", "rows": [{"key": "lock", "count": 2}, {"key": 7}, "settings"]},
            {"rows": []},
            7,
        ]});
        let read = recent_of(&prefs);
        assert_eq!(read.networks.len(), 1);
        assert_eq!(
            read.of("x"),
            [RecentRow {
                key: "lock".into(),
                count: 2
            }]
        );
    }
}
