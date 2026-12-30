//! Where the computers of a network are, kept in its record: as an invitation named them, and as each of them said itself
//! once this device was on it. Anybody writes an invitation, so what one says leads this device alone, which asks whoever
//! it finds there for its card first (`ducktape_reach`).

use ducklink::Computer;
use noded_client::hex::{hex_decode, hex_encode};
use noded_client::wire::Whereabouts;

use super::super::known_by::card_of;
use super::super::networks::{KnownComputer, NetworkRecord, networks, on_chain};

/// Each computer known of the network of `record`, at every address this device goes to it at.
pub(super) fn gone_to(record: &NetworkRecord) -> Vec<Computer> {
    each_at(record, |known| {
        let said = [known.inside.as_slice(), known.outside.as_slice()].concat();
        let named = known.named.iter().filter(|at| !said.contains(at));
        let named: Vec<String> = named.cloned().collect();
        [said, named].concat()
    })
}

/// The same as the link this device was given names them.
pub(super) fn named(record: &NetworkRecord) -> Vec<Computer> {
    each_at(record, |known| known.named.clone())
}

/// Where `computer` said it is on the internet. Where it is on its own network stays out: from another one, that is some
/// stranger's address.
pub(in crate::backend) fn outside_at(record: &NetworkRecord, computer: &[u8]) -> Vec<String> {
    let outside = each_at(record, |known| known.outside.clone());
    let mut its_own = outside.into_iter().filter(|known| known.key == computer);
    its_own.next().map(|known| known.at).unwrap_or_default()
}

/// The same as a link of this device names them: only where each said it is itself. Links are passed on, so where a
/// computer is on the internet stands in none.
pub(super) fn named_in_a_link(record: &NetworkRecord) -> Vec<Computer> {
    each_at(record, |known| known.inside.clone())
}

fn each_at(record: &NetworkRecord, at: impl Fn(&KnownComputer) -> Vec<String>) -> Vec<Computer> {
    let known = record.by_link.computers.iter();
    let known = known.filter_map(|known| {
        let key = hex_decode(&known.key).ok()?;
        Some(Computer { key, at: at(known) })
    });
    known.filter(|computer| !computer.at.is_empty()).collect()
}

/// A link names `computers`, in place of those the link before it named. What a computer said itself stays.
pub(super) fn takes(record: &mut NetworkRecord, computers: &[Computer]) {
    let known = &mut record.by_link.computers;
    for known in known.iter_mut() {
        known.named.clear();
    }
    for Computer { key, at } in computers {
        let key = hex_encode(key);
        match known.iter_mut().find(|known| known.key == key) {
            Some(known) => known.named.clone_from(at),
            None => known.push(KnownComputer {
                key,
                named: at.clone(),
                ..KnownComputer::default()
            }),
        }
    }
    known.retain(KnownComputer::is_somewhere);
}

/// The computer of `chain` that this device is on, the one whose card it took last, said where it is: that is all that is
/// known of it from here on. What it says of another counts for nothing. True when that is news.
pub fn note_whereabouts(chain: &str, said: &Whereabouts) -> bool {
    let now = KnownComputer {
        key: hex_encode(&said.computer),
        inside: said.inside.clone(),
        outside: said.outside.clone(),
        named: Vec::new(),
    };
    let records = networks();
    let record = (records.iter()).find(|record| record.chain().as_deref() == Some(chain));
    let is_news = record.is_some_and(|record| {
        let is_of_itself = card_of(record).is_some_and(|card| card.computer == said.computer);
        is_of_itself && !record.by_link.computers.contains(&now)
    });
    if is_news {
        on_chain(chain, move |record| {
            let known = &mut record.by_link.computers;
            known.retain(|known| known.key != now.key);
            known.push(now.clone());
        });
    }
    is_news
}
