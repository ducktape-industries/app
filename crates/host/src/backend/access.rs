//! What this device holds to reach each node it knows from anywhere: the node's own signed access info
//! (`node_seal::reach::Pass`, an invite's secret with it until that is spent) and this device's proof for
//! the node's halo, kept in prefs.json by the node's URL while the URL is a known node.

use node_seal::reach::Pass;

use super::prefs::{edit_prefs, read_prefs};
use super::{RecentEndpoint, add_endpoints};

const KEPT: &str = "node_access";

/// One node's access info as this device holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldAccess {
    pub url: String,
    pub pass: Pass,
    pub proof: Option<Vec<u8>>,
}

/// Every node's access info this device holds.
pub fn held_access() -> Vec<HeldAccess> {
    held_in(&read_prefs().unwrap_or_default())
}

fn held_in(prefs: &serde_json::Value) -> Vec<HeldAccess> {
    prefs[KEPT]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(url, held)| {
            Some(HeldAccess {
                url: url.clone(),
                pass: Pass::read(held["pass"].as_str()?).ok()?,
                proof: held["proof"]
                    .as_str()
                    .and_then(|proof| noded_client::hex::hex_decode(proof).ok()),
            })
        })
        .collect()
}

/// Takes `fresh` for the node at `url`: whole when none is held, else only the same node key's word,
/// its access info when its sequence is higher and its invite when it brings one. True when it
/// changed what is held.
pub fn note_access(url: &str, fresh: Pass) -> bool {
    let mut changed = false;
    edit_prefs(|prefs| changed = noted(prefs, url, fresh));
    changed
}

fn noted(prefs: &mut serde_json::Value, url: &str, fresh: Pass) -> bool {
    let held = held_in(prefs).into_iter().find(|held| held.url == url);
    let Some(pass) = kept(held.as_ref().map(|held| &held.pass), fresh) else {
        return false;
    };
    let proof = held.and_then(|held| held.proof);
    prefs[KEPT][url] = entry(&pass, proof.as_deref());
    true
}

fn kept(held: Option<&Pass>, fresh: Pass) -> Option<Pass> {
    let Some(held) = held else {
        return Some(fresh);
    };
    let same_node = held.signed.access.node == fresh.signed.access.node;
    if !same_node {
        return None;
    }
    let newer = fresh.signed.access.sequence > held.signed.access.sequence;
    let signed = match newer {
        true => fresh.signed,
        false => held.signed.clone(),
    };
    let pass = Pass {
        signed,
        invite: fresh.invite.or(held.invite),
    };
    (pass != *held).then_some(pass)
}

/// Opens access info a person brought: the node is known under the URL this device already holds
/// its access info by, else under one no address answers (`<node key>.invalid`), so only the way
/// its coordinators open reaches it. The URL it is known by.
pub fn open_access(pass: Pass) -> String {
    let node = pass.signed.access.node;
    let held = held_access()
        .into_iter()
        .find(|held| held.pass.signed.access.node == node);
    let url = held.map_or_else(|| reached_only(&node), |held| held.url);
    add_endpoints(vec![RecentEndpoint {
        url: url.clone(),
        network: pass.signed.access.chain.clone(),
        ..RecentEndpoint::default()
    }]);
    note_access(&url, pass);
    url
}

fn reached_only(node: &[u8; 32]) -> String {
    let key = noded_client::hex::hex_encode(node);
    let (first, second) = key.split_at(key.len() / 2);
    format!("https://{first}.{second}.invalid")
}

/// This device's proof for the node at `url`, kept beside its access info.
pub fn note_proof(url: &str, proof: Vec<u8>) {
    edit_prefs(|prefs| {
        let held = held_in(prefs).into_iter().find(|held| held.url == url);
        if let Some(held) = held {
            prefs[KEPT][url] = entry(&held.pass, Some(&proof));
        }
    });
}

/// The public key of the invite held for the node at `url`, which identity's invited ops name.
pub(super) fn invite_key(url: &str) -> Option<Vec<u8>> {
    let held = held_access().into_iter().find(|held| held.url == url)?;
    held.pass.invite_key().map(Vec::from)
}

/// The signature of the invite secret held for the node at `url` over `message` under `namespace`.
pub(super) fn invite_signs(url: &str, namespace: &[u8], message: &[u8]) -> Option<Vec<u8>> {
    let held = held_access().into_iter().find(|held| held.url == url)?;
    held.pass.invite_signs(namespace, message)
}

/// A fresh device invite to the node at `url`: its secret's public key, and the text that carries
/// the secret with the node's access info.
pub fn device_invite(url: &str) -> Option<(Vec<u8>, String)> {
    let held = held_access().into_iter().find(|held| held.url == url)?;
    let pass = Pass::inviting(held.pass.signed);
    Some((pass.invite_key()?.to_vec(), pass.write()))
}

/// The invite the node at `url` was opened with is spent: only its access info stays.
pub fn spend_invite(url: &str) {
    edit_prefs(|prefs| {
        let held = held_in(prefs).into_iter().find(|held| held.url == url);
        if let Some(held) = held {
            let pass = Pass {
                invite: None,
                ..held.pass
            };
            prefs[KEPT][url] = entry(&pass, held.proof.as_deref());
        }
    });
}

/// Drops the access info held for the node at `url` where it is not `node`'s. True when it did.
pub fn drop_another(url: &str, node: &[u8]) -> bool {
    let mut dropped = false;
    edit_prefs(|prefs| dropped = another_dropped(prefs, url, node));
    dropped
}

fn another_dropped(prefs: &mut serde_json::Value, url: &str, node: &[u8]) -> bool {
    let another = held_in(prefs)
        .iter()
        .any(|held| held.url == url && held.pass.signed.access.node != node);
    if !another {
        return false;
    }
    if let Some(held) = prefs[KEPT].as_object_mut() {
        held.remove(url);
    }
    true
}

/// Drops the access info of every URL `known` does not name.
pub(super) fn keep_only(prefs: &mut serde_json::Value, known: &[String]) {
    if let Some(held) = prefs[KEPT].as_object_mut() {
        held.retain(|url, _| known.contains(url));
    }
}

fn entry(pass: &Pass, proof: Option<&[u8]>) -> serde_json::Value {
    serde_json::json!({
        "pass": pass.write(),
        "proof": proof.map(noded_client::hex::hex_encode),
    })
}

#[cfg(test)]
mod tests;
