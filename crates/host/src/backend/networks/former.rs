//! The networks as a prefs.json from before `networks` kept them, each fact under a key of its own:
//! read once into records and removed with the first write.

use std::collections::BTreeMap;

use serde_json::Value;

use super::{Access, NetworkPlace, NetworkRecord, NodeRecord, RecentEndpoint, digest};

const KEYS: [&str; 8] = [
    "endpoints",
    "network_order",
    "network_marks",
    "node_access",
    "verification",
    "halos_off",
    "device_keys",
    "notify_views",
];

/// Where the push registrar once kept each node's chain beside its enrollments.
const PUSH: &str = "push_registrar";

pub(super) fn remove(prefs: &mut Value) {
    if let Some(prefs) = prefs.as_object_mut() {
        for key in KEYS {
            prefs.remove(key);
        }
    }
    if let Some(registrar) = prefs.get_mut(PUSH).and_then(Value::as_object_mut) {
        registrar.remove("nodes");
    }
}

pub(super) fn networks_in(prefs: &Value) -> Vec<NetworkRecord> {
    let listed: Vec<RecentEndpoint> = (prefs["endpoints"].as_array().into_iter().flatten())
        .filter_map(endpoint)
        .collect();
    let mut records: Vec<NetworkRecord> = Vec::new();
    for (at, node) in listed.iter().enumerate() {
        let kept = NodeRecord {
            url: node.url.clone(),
            reached: (listed.len() - at) as u64,
            ..NodeRecord::default()
        };
        match records.iter_mut().find(|record| one_network(record, node)) {
            Some(record) => {
                record.genesis = record.genesis.or(node.genesis);
                record.signed_in |= node.signed_in;
                record.nodes.push(kept);
            }
            None => records.push(NetworkRecord {
                network: node.network.clone(),
                founded: node.founded,
                genesis: node.genesis,
                signed_in: node.signed_in,
                nodes: vec![kept],
                ..NetworkRecord::default()
            }),
        }
    }
    let order: Vec<NetworkPlace> = (prefs["network_order"].as_array().into_iter().flatten())
        .filter_map(place)
        .collect();
    records.sort_by_key(|record| {
        let stands = |place: &NetworkPlace| {
            let differs = matches!((place.genesis, record.genesis), (Some(a), Some(b)) if a != b);
            place.network == record.network && place.founded == record.founded && !differs
        };
        order.iter().position(stands).unwrap_or(order.len())
    });
    let notices = notices(prefs);
    for record in &mut records {
        fill(record, prefs, &notices);
    }
    records
}

fn one_network(record: &NetworkRecord, node: &RecentEndpoint) -> bool {
    let differs = matches!((record.genesis, node.genesis), (Some(a), Some(b)) if a != b);
    record.network == node.network && record.founded == node.founded && !differs
}

fn fill(record: &mut NetworkRecord, prefs: &Value, notices: &BTreeMap<String, String>) {
    record.notices = notices.clone();
    if let Some(genesis) = record.genesis {
        let key = noded_client::hex::hex_encode(&genesis);
        let chain = ducklink::ChainId::of(&record.network, &genesis)
            .map_or_else(|| record.network.clone(), |chain| chain.to_string());
        record.picture = prefs["network_marks"][&key].as_str().and_then(digest::of);
        record.halo_off = (prefs["halos_off"].as_array().into_iter().flatten())
            .any(|off| off.as_str() == Some(chain.as_str()));
        for node in &mut record.nodes {
            let verified = &prefs["verification"][&chain][&node.url];
            node.verify = verified.as_bool().unwrap_or_default();
        }
    }
    for node in &mut record.nodes {
        node.access = access(&prefs["node_access"][&node.url]);
    }
}

fn notices(prefs: &Value) -> BTreeMap<String, String> {
    (prefs["notify_views"].as_object().into_iter().flatten())
        .filter_map(|(program, word)| Some((program.clone(), word.as_str()?.to_owned())))
        .collect()
}

fn access(value: &Value) -> Option<Access> {
    Some(Access {
        pass: value["pass"].as_str()?.to_owned(),
        proof: value["proof"].as_str().map(str::to_owned),
        halo: None,
    })
}

fn endpoint(value: &Value) -> Option<RecentEndpoint> {
    Some(RecentEndpoint {
        url: value["url"].as_str()?.to_owned(),
        network: value["network"].as_str()?.to_owned(),
        founded: value["founded"].as_u64().unwrap_or_default(),
        genesis: value["genesis"].as_str().and_then(digest::of),
        signed_in: value["signed_in"].as_bool().unwrap_or_default(),
    })
}

fn place(value: &Value) -> Option<NetworkPlace> {
    Some(NetworkPlace {
        network: value["network"].as_str()?.to_owned(),
        founded: value["founded"].as_u64().unwrap_or_default(),
        genesis: value["genesis"].as_str().and_then(digest::of),
    })
}
