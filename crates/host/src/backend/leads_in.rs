//! What leads into a network this device is on, for its person to hand on: the network's link or its web address, which
//! lead any device there and let nobody in, and the link that lets in whom it says.

use abi::role::halo::Coordinator;
use ducklink::{ChainId, Computer, Lets, NetworkLink};
use noded_client::endpoint::{address_now, is_on_this_computer};
use noded_client::hex::hex_decode;
use noded_client::identity::WaysThere;

use super::known_by::card_of;
use super::networks::{KnownComputer, NetworkRecord, has_address, networks, on_chain};
use super::{Lead, LeadBy, WayThere};

const ON_THE_WEB: &str = "https://";

/// Who introduces a device to a network that a link alone names: every app asks this one.
pub(super) fn default_introducer() -> Coordinator {
    let (key, at) = publisher::INTRODUCER;
    Coordinator {
        key: hex_decode(key).expect("publisher.env names a key in hex"),
        at: at.to_owned(),
    }
}

/// What a person tells somebody who asks where the network of the node at `url` is: its link, where the introducer every
/// app asks finds the network by it, else its web address. That nothing leads there is said once its computers said so.
pub fn lead_to(records: &[NetworkRecord], url: &str) -> WayThere {
    let Some(record) = records.iter().find(|record| record.holds(url)) else {
        return WayThere::Unheard;
    };
    let link = link_of(record).map(|link| (LeadBy::Link, link));
    let address = || Some((LeadBy::Address, web_address(record, url)?));
    match (link.or_else(address), record.by_link.every_app_finds) {
        (Some((by, to)), _) => WayThere::By(Lead {
            by,
            to,
            anyone_joins: card_of(record).map(|card| card.anyone_joins),
        }),
        (None, Some(_)) => WayThere::Nothing,
        (None, None) => WayThere::Unheard,
    }
}

fn link_of(record: &NetworkRecord) -> Option<String> {
    let leads_there = record.by_link.every_app_finds == Some(true);
    let genesis = record.genesis.filter(|_| leads_there)?;
    let link = NetworkLink {
        network: ChainId::of(&record.network, &genesis)?,
        brings: None,
    };
    Some(link.to_string())
}

/// The address that a computer of the network registered, the same for whoever asks, else one this device knows a node of
/// it by.
fn web_address(record: &NetworkRecord, url: &str) -> Option<String> {
    let known = record.nodes.iter().map(|node| &node.url);
    let in_use = known.clone().filter(|known| *known == url);
    let mut addresses = record.on_the_web.iter().chain(in_use).chain(known);
    let is_on_the_web = |url: &&String| has_address(url) && url.starts_with(ON_THE_WEB);
    addresses.find(is_on_the_web).cloned()
}

/// The link that lets whom it says into the network of the node at `url`. It names who introduces a device there, or
/// where the computers are on their own networks where the network lists nobody. None where an introducer it lists does
/// not find it by its link, since a network chooses to be found so and takes that back, and where nothing leads there.
pub fn link_into(records: &[NetworkRecord], url: &str, lets: Lets) -> Option<String> {
    let record = records.iter().find(|record| record.holds(url))?;
    let card = card_of(record)?;
    let computers = match lists_nobody(record)? {
        true => Some(named_in_a_link(record)).filter(|named| !named.is_empty())?,
        false if record.by_link.found => Vec::new(),
        false => return None,
    };
    Some(card.link(lets, computers)?.to_string())
}

/// The link that adds another device, or a computer, of whoever this device is on the network of the node at `url`.
pub fn link_of_a_device(url: &str) -> Option<String> {
    link_into(&networks(), url, Lets::OwnDevice)
}

/// The address that another device of whoever this device is opens the network of the node at `url` by: one that opens
/// from anywhere, else the one in use where that opens on another device too.
pub fn address_of_a_device(records: &[NetworkRecord], url: &str) -> Option<String> {
    let record = records.iter().find(|record| record.holds(url));
    let opens_there = !url.is_empty() && has_address(url) && !is_on_this_computer(url);
    let in_use = || opens_there.then(|| address_now(url));
    let on_the_web = record.and_then(|record| web_address(record, url));
    on_the_web.or_else(in_use)
}

/// Whether the network of `record` lists nobody who introduces a device to it. None before it gave a card.
pub(super) fn lists_nobody(record: &NetworkRecord) -> Option<bool> {
    Some(card_of(record)?.coordinators.list.is_empty())
}

/// Each computer of the network of `record` where it said itself that it is on its own network. Links are passed on, so
/// where a computer is on the internet stands in none.
fn named_in_a_link(record: &NetworkRecord) -> Vec<Computer> {
    let inside = |known: &KnownComputer| {
        let at = Some(known.inside.clone()).filter(|at| !at.is_empty())?;
        let key = hex_decode(&known.key).ok()?;
        Some(Computer { key, at })
    };
    record.by_link.computers.iter().filter_map(inside).collect()
}

/// The computers of `chain` said how any device gets there. True when that is news.
pub fn note_ways_there(chain: &str, ways: &WaysThere) -> bool {
    let every_apps = default_introducer().key;
    let every_app_finds = (ways.through.as_ref()).map(|through| through.contains(&every_apps));
    let records = networks();
    let record = (records.iter()).find(|record| record.chain().as_deref() == Some(chain));
    let is_news = record.is_some_and(|record| {
        record.by_link.found != ways.by_link
            || record.by_link.every_app_finds != every_app_finds
            || record.on_the_web != ways.on_the_web
    });
    if is_news {
        let ways = ways.clone();
        on_chain(chain, move |record| {
            record.by_link.found = ways.by_link;
            record.by_link.every_app_finds = every_app_finds;
            record.on_the_web.clone_from(&ways.on_the_web);
        });
    }
    is_news
}

#[cfg(test)]
mod tests;
