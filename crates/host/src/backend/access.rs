//! What this device holds to reach each node it knows from anywhere: the node's own signed access info
//! (`node_seal::reach::Pass`, an invite's secret with it until that is spent) and this device's proof for
//! the node's halo, kept with the node in its network's record (`networks`).

use node_seal::reach::{Pass, Proof, Unread};
use noded_client::endpoint::UNADDRESSED;

use super::networks::{
    Access, NetworkRecord, access_of, add_unreached, edit_networks, keep_access, networks,
};

/// The access info a person brought, in any form [`Pass::read`] takes. None where the text is none.
pub fn access_pasted(text: &str) -> Option<Result<Pass, Unread>> {
    match Pass::read(text) {
        Err(Unread::Prefix) => None,
        read => Some(read),
    }
}

pub fn holds_access(text: &str) -> bool {
    access_pasted(text).is_some()
}

/// One node's access info as this device holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldAccess {
    pub url: String,
    pub pass: Pass,
    pub proof: Option<Vec<u8>>,
}

impl HeldAccess {
    pub fn is_vouched_by(&self, key: &str) -> bool {
        let proof = self.proof.as_deref().and_then(Proof::read);
        matches!(proof, Some(Proof::Account { key: signed, .. })
            if noded_client::hex::hex_encode(&signed) == key)
    }
}

/// Every node's access info this device holds.
pub fn held_access() -> Vec<HeldAccess> {
    held_in(&networks())
}

/// The access info the nodes of `records` hold.
pub fn held_in(records: &[NetworkRecord]) -> Vec<HeldAccess> {
    (records.iter().flat_map(|record| &record.nodes))
        .filter_map(|node| read(&node.url, node.access.as_ref()?))
        .collect()
}

fn read(url: &str, held: &Access) -> Option<HeldAccess> {
    Some(HeldAccess {
        url: url.to_owned(),
        pass: Pass::read(&held.pass).ok()?,
        proof: (held.proof.as_ref()).and_then(|proof| noded_client::hex::hex_decode(proof).ok()),
    })
}

fn held_at(records: &[NetworkRecord], url: &str) -> Option<HeldAccess> {
    read(url, access_of(records, url)?)
}

/// Takes `fresh` for the known node at `url`: whole when none is held, else only the same node key's
/// word, its access info when its sequence is higher and its invite when it brings one. True when
/// it changed what is held.
pub fn note_access(url: &str, fresh: Pass) -> bool {
    let news = noted(&mut networks(), url, fresh.clone());
    if news {
        let url = url.to_owned();
        edit_networks(move |records| {
            noted(records, &url, fresh.clone());
        });
    }
    news
}

fn noted(records: &mut [NetworkRecord], url: &str, fresh: Pass) -> bool {
    let held = held_at(records, url);
    let Some(pass) = kept(held.as_ref().map(|held| &held.pass), fresh) else {
        return false;
    };
    let proof = held.and_then(|held| held.proof);
    keep_access(records, url, Some(entry(&pass, proof.as_deref())));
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
    add_unreached(&url, &pass.signed.access.chain);
    note_access(&url, pass);
    url
}

fn reached_only(node: &[u8; 32]) -> String {
    let key = noded_client::hex::hex_encode(node);
    let (first, second) = key.split_at(key.len() / 2);
    format!("https://{first}.{second}{UNADDRESSED}")
}

/// This device's proof for the node at `url`, kept beside its access info.
pub fn note_proof(url: &str, proof: Vec<u8>) {
    let url = url.to_owned();
    edit_networks(move |records| {
        if let Some(held) = held_at(records, &url) {
            keep_access(records, &url, Some(entry(&held.pass, Some(&proof))));
        }
    });
}

/// The public key of the invite held for the node at `url`, which identity's invited ops name.
pub(super) fn invite_key(url: &str) -> Option<Vec<u8>> {
    let held = held_at(&networks(), url)?;
    held.pass.invite_key().map(Vec::from)
}

/// The signature of the invite secret held for the node at `url` over `message` under `namespace`.
pub(super) fn invite_signs(url: &str, namespace: &[u8], message: &[u8]) -> Option<Vec<u8>> {
    let held = held_at(&networks(), url)?;
    held.pass.invite_signs(namespace, message)
}

pub async fn device_invite(client: &noded_client::Client) -> Option<(Vec<u8>, String)> {
    let answer = client.access(None).await.ok();
    let now = answer.and_then(|text| Pass::read(&text).ok());
    inviting(&networks(), client.endpoint(), now)
}

fn inviting(records: &[NetworkRecord], url: &str, now: Option<Pass>) -> Option<(Vec<u8>, String)> {
    let held = held_at(records, url).map(|held| held.pass);
    let newer = now.and_then(|now| kept(held.as_ref(), now));
    let pass = Pass::inviting(newer.or(held)?.signed);
    Some((pass.invite_key()?.to_vec(), pass.linked()))
}

/// The invite the node at `url` was opened with is spent: only its access info stays.
pub fn spend_invite(url: &str) {
    let url = url.to_owned();
    edit_networks(move |records| {
        if let Some(held) = held_at(records, &url) {
            let pass = Pass {
                invite: None,
                ..held.pass
            };
            keep_access(records, &url, Some(entry(&pass, held.proof.as_deref())));
        }
    });
}

/// Drops the access info held for the node at `url` where it is not `node`'s. True when it did.
pub fn drop_another(url: &str, node: &[u8]) -> bool {
    let another = another_dropped(&mut networks(), url, node);
    if another {
        let (url, node) = (url.to_owned(), node.to_owned());
        edit_networks(move |records| {
            another_dropped(records, &url, &node);
        });
    }
    another
}

fn another_dropped(records: &mut [NetworkRecord], url: &str, node: &[u8]) -> bool {
    let another = held_at(records, url).is_some_and(|held| held.pass.signed.access.node != node);
    if another {
        keep_access(records, url, None);
    }
    another
}

fn entry(pass: &Pass, proof: Option<&[u8]>) -> Access {
    Access {
        pass: pass.write(),
        proof: proof.map(noded_client::hex::hex_encode),
    }
}

#[cfg(test)]
mod tests;
