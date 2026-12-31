//! What this device holds to reach each node it knows from anywhere: the node's own signed access info
//! (`node_seal::reach::Pass`, an invite's secret with it until that is spent) and this device's proof for
//! the node's halo, kept with the node in its network's record (`networks`).

use ducklink::Lets;
use node_seal::invite::Invite;
use node_seal::reach::{Pass, Proof};
use noded_client::endpoint::UNADDRESSED;
use noded_client::hex::{hex_decode, hex_encode};

use super::by_link;
use super::leads_in;
use super::networks::{
    Access, NetworkRecord, NodeRecord, access_of, add_unreached, edit_networks, keep_access,
    networks,
};

/// One node's access info as this device holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldAccess {
    pub url: String,
    pub pass: Pass,
    pub proof: Option<Vec<u8>>,
    /// Where the node said it is on the internet, its halo's `host:port` at each address there.
    pub at: Vec<String>,
    halo: Option<String>,
}

impl HeldAccess {
    /// Whether the account key `key` signed its proof for the halo key `halo`: the node takes this
    /// device by no other.
    pub fn is_vouched_by(&self, key: &str, halo: &[u8; 32]) -> bool {
        let proof = self.proof.as_deref().and_then(Proof::read);
        let is_for_the_halo = self.halo == Some(hex_encode(halo));
        is_for_the_halo
            && matches!(proof, Some(Proof::Account { key: signed, .. }) if hex_encode(&signed) == key)
    }
}

/// Every node's access info this device holds.
pub fn held_access() -> Vec<HeldAccess> {
    held_in(&networks())
}

/// The access info the nodes of `records` hold.
pub fn held_in(records: &[NetworkRecord]) -> Vec<HeldAccess> {
    let of_each = |record: &NetworkRecord| -> Vec<HeldAccess> {
        let nodes = record.nodes.iter();
        nodes.filter_map(|node| read(record, node)).collect()
    };
    records.iter().flat_map(of_each).collect()
}

fn read(record: &NetworkRecord, node: &NodeRecord) -> Option<HeldAccess> {
    let held = node.access.as_ref()?;
    let pass = Pass::read(&held.pass).ok()?;
    Some(HeldAccess {
        url: node.url.clone(),
        at: by_link::outside_at(record, &pass.signed.access.node),
        pass,
        proof: (held.proof.as_ref()).and_then(|proof| hex_decode(proof).ok()),
        halo: held.halo.clone(),
    })
}

fn held_at(records: &[NetworkRecord], url: &str) -> Option<HeldAccess> {
    let mut held = held_in(records).into_iter();
    held.find(|held| held.url == url)
}

/// Takes `fresh` for the known node at `url`: whole when none is held, else only the same node key's
/// word, its access info when its sequence is higher and its invite when it brings one. A network this
/// device was let in on by its link needs none. True when it changed what is held.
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
    let of_it = records.iter().find(|record| record.holds(url));
    if of_it.is_some_and(|record| record.by_link.let_in_by.is_some()) {
        return false;
    }
    let held = held_at(records, url);
    let Some(pass) = kept(held.as_ref().map(|held| &held.pass), fresh) else {
        return false;
    };
    edit_access(records, url, |access| access.pass = pass.write());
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
    let key = hex_encode(node);
    let (first, second) = key.split_at(key.len() / 2);
    format!("https://{first}.{second}{UNADDRESSED}")
}

/// This device's proof for the node at `url`, signed for its halo key `halo`, kept beside the node's
/// access info.
pub fn note_proof(url: &str, proof: Vec<u8>, halo: [u8; 32]) {
    let url = url.to_owned();
    edit_networks(move |records| {
        if held_at(records, &url).is_some() {
            edit_access(records, &url, |access| {
                access.proof = Some(hex_encode(&proof));
                access.halo = Some(hex_encode(&halo));
            });
        }
    });
}

/// The invite the node at `url` was opened with, while it is not spent.
pub(super) fn invite_at(url: &str) -> Option<Invite> {
    let records = networks();
    let held = || held_at(&records, url)?.pass.invite.map(Invite);
    by_link::invite_at(&records, url).or_else(held)
}

/// An invite to the network of `client`'s node: the key identity lists it by, and the link that brings somebody in
/// with it, or the node's access info where no link leads into the network.
pub async fn device_invite(client: &noded_client::Client) -> Option<(Vec<u8>, String)> {
    by_link::hears_where_it_is(client).await;
    let invite = Invite::mint();
    let lets = Lets::Invited(invite.0);
    if let Some(link) = leads_in::link_into(&networks(), client.endpoint(), lets) {
        return Some((invite.key().to_vec(), link));
    }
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
    super::reach::note_invited(url, false);
    let url = url.to_owned();
    edit_networks(move |records| {
        by_link::spend_invite(records, &url);
        if let Some(held) = held_at(records, &url) {
            let pass = Pass {
                invite: None,
                ..held.pass
            };
            edit_access(records, &url, |access| access.pass = pass.write());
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

fn edit_access(records: &mut [NetworkRecord], url: &str, edit: impl FnOnce(&mut Access)) {
    let mut access = access_of(records, url).cloned().unwrap_or_default();
    edit(&mut access);
    keep_access(records, url, Some(access));
}

#[cfg(test)]
mod tests;
