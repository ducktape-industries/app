//! What Spotlight ran, one list across every network, kept in prefs.json under `spotlight_ran`:
//! its empty input lists those rows first, and its ranking breaks ties by them. The record kept
//! per network before (`spotlight_recent`) seeds it once and is never written again.

use super::prefs::{edit_prefs, read_prefs};

const KEPT: usize = 80;

/// A row Spotlight ran: its network's chain (none for a row of the whole app), its key, and how
/// many times it ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentRow {
    pub chain: Option<String>,
    pub key: String,
    pub count: u64,
}

impl RecentRow {
    pub fn records(&self, chain: Option<&str>, key: &str) -> bool {
        let of_the_network = match chain {
            Some(chain) => self.chain.as_deref() == Some(chain),
            None => true,
        };
        self.key == key && of_the_network
    }
}

/// Every row Spotlight ran, the most recently run first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpotlightRecent {
    pub rows: Vec<RecentRow>,
}

impl SpotlightRecent {
    pub fn standing(&self, chain: Option<&str>, key: &str) -> Option<(usize, u64)> {
        let at = self.rows.iter().position(|row| row.records(chain, key))?;
        Some((at, self.rows[at].count))
    }

    pub fn noted(&self, chain: Option<&str>, key: &str) -> Self {
        let (ran, mut rows): (Vec<RecentRow>, Vec<RecentRow>) = self
            .rows
            .iter()
            .cloned()
            .partition(|row| row.records(chain, key));
        let count = ran.iter().map(|row| row.count).sum::<u64>() + 1;
        rows.insert(
            0,
            RecentRow {
                chain: chain.map(str::to_owned),
                key: key.to_owned(),
                count,
            },
        );
        rows.truncate(KEPT);
        Self { rows }
    }
}

pub fn load_spotlight_recent() -> SpotlightRecent {
    recent_of(&read_prefs().unwrap_or_default())
}

pub fn note_spotlight(chain: Option<&str>, key: &str) -> crate::disk::Landing {
    let (chain, key) = (chain.map(str::to_owned), key.to_owned());
    edit_prefs(move |prefs| {
        let ran = recent_of(prefs).noted(chain.as_deref(), &key);
        prefs["spotlight_ran"] = json_of(&ran);
    })
}

fn recent_of(prefs: &serde_json::Value) -> SpotlightRecent {
    let rows = match prefs["spotlight_ran"].as_array() {
        Some(ran) => ran.iter().filter_map(row_of_json).take(KEPT).collect(),
        None => seeded(&prefs["spotlight_recent"]),
    };
    SpotlightRecent { rows }
}

fn seeded(per_network: &serde_json::Value) -> Vec<RecentRow> {
    let networks = per_network
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    networks
        .iter()
        .filter_map(|network| {
            let chain = network.get("chain")?.as_str()?.to_owned();
            let rows = network.get("rows")?.as_array()?;
            Some(rows.iter().filter_map(move |row| {
                Some(RecentRow {
                    chain: Some(chain.clone()),
                    key: row.get("key")?.as_str()?.to_owned(),
                    count: row.get("count")?.as_u64()?,
                })
            }))
        })
        .flatten()
        .take(KEPT)
        .collect()
}

fn row_of_json(value: &serde_json::Value) -> Option<RecentRow> {
    let chain = match value.get("chain") {
        None => None,
        Some(chain) => Some(chain.as_str()?.to_owned()),
    };
    Some(RecentRow {
        chain,
        key: value.get("key")?.as_str()?.to_owned(),
        count: value.get("count")?.as_u64()?,
    })
}

fn json_of(recent: &SpotlightRecent) -> serde_json::Value {
    let row = |row: &RecentRow| match &row.chain {
        Some(chain) => serde_json::json!({"chain": chain, "key": row.key, "count": row.count}),
        None => serde_json::json!({"key": row.key, "count": row.count}),
    };
    serde_json::Value::Array(recent.rows.iter().map(row).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(recent: &SpotlightRecent) -> Vec<(Option<&str>, &str)> {
        (recent.rows.iter())
            .map(|row| (row.chain.as_deref(), row.key.as_str()))
            .collect()
    }

    #[test]
    fn a_row_run_again_moves_to_the_front_and_counts_once_more() {
        let recent = SpotlightRecent::default()
            .noted(Some("a"), "program/chat")
            .noted(None, "settings")
            .noted(Some("a"), "program/chat");
        assert_eq!(
            keys(&recent),
            [(Some("a"), "program/chat"), (None, "settings")]
        );
        assert_eq!(recent.rows[0].count, 2);
        assert_eq!(recent.rows[1].count, 1);
    }

    #[test]
    fn one_list_holds_every_networks_rows_most_recent_first_and_keeps_eighty() {
        let mut recent = SpotlightRecent::default()
            .noted(Some("a"), "program/chat")
            .noted(Some("b"), "program/chat");
        assert_eq!(
            keys(&recent),
            [(Some("b"), "program/chat"), (Some("a"), "program/chat")]
        );
        assert_eq!(recent.standing(Some("a"), "program/chat"), Some((1, 1)));
        for nth in 0..90 {
            recent = recent.noted(Some("c"), &format!("row/{nth}"));
        }
        assert_eq!(recent.rows.len(), 80);
        assert_eq!(recent.rows[0].key, "row/89");
        assert_eq!(recent.standing(Some("a"), "program/chat"), None);
    }

    #[test]
    fn a_row_of_the_whole_app_takes_up_every_entry_of_its_key_whatever_network_ran_it() {
        let recent = SpotlightRecent {
            rows: vec![
                RecentRow {
                    chain: Some("a".into()),
                    key: "settings".into(),
                    count: 2,
                },
                RecentRow {
                    chain: Some("a".into()),
                    key: "program/chat".into(),
                    count: 1,
                },
                RecentRow {
                    chain: Some("b".into()),
                    key: "settings".into(),
                    count: 3,
                },
            ],
        };
        assert_eq!(recent.standing(None, "settings"), Some((0, 2)));
        assert_eq!(recent.standing(Some("b"), "program/chat"), None);
        let noted = recent.noted(None, "settings");
        assert_eq!(
            keys(&noted),
            [(None, "settings"), (Some("a"), "program/chat")]
        );
        assert_eq!(noted.rows[0].count, 6);
    }

    #[test]
    fn the_record_per_network_seeds_the_list_once_and_is_never_written() {
        let before = serde_json::json!([
            {"chain": "spotlight-b", "rows": [{"key": "program/forge", "count": 2}, {"key": 7}]},
            {"chain": "spotlight-a", "rows": [{"key": "settings", "count": 1}]},
            {"rows": []},
        ]);
        let seeded = recent_of(&serde_json::json!({"spotlight_recent": before.clone()}));
        assert_eq!(
            keys(&seeded),
            [
                (Some("spotlight-b"), "program/forge"),
                (Some("spotlight-a"), "settings")
            ]
        );
        let old = before.clone();
        assert!(
            edit_prefs(move |prefs| {
                prefs["spotlight_recent"] = old.clone();
                if let Some(prefs) = prefs.as_object_mut() {
                    prefs.remove("spotlight_ran");
                }
            })
            .stands()
        );
        let loaded = load_spotlight_recent();
        assert_eq!(loaded, seeded);
        let ran = loaded.noted(None, "help");
        assert!(note_spotlight(None, "help").stands());
        let prefs = read_prefs().expect("prefs.json");
        assert_eq!(
            prefs["spotlight_recent"], before,
            "the old record stays as it was"
        );
        assert_eq!(load_spotlight_recent(), ran);
    }

    #[test]
    fn an_unreadable_entry_is_dropped() {
        let prefs = serde_json::json!({"spotlight_ran": [
            {"chain": "x", "key": "lock", "count": 2},
            {"key": "help", "count": 1},
            {"chain": 7, "key": "settings", "count": 1},
            {"key": 7},
            "settings",
        ]});
        assert_eq!(
            keys(&recent_of(&prefs)),
            [(Some("x"), "lock"), (None, "help")]
        );
    }
}
