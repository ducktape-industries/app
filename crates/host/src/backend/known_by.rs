//! The computers this device knows each network by, kept in its record (`networks`) and held where the client signs
//! (`noded_client::known_by`). They are those of the card its first node gave, or of the card that opened it, and from
//! then on whoever they signed for.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use finding::Card;
use noded_client::hex::{hex_decode, hex_encode};
use noded_client::known_by::{self, KnownBy, Trust};

use super::networks::{NetworkRecord, edit_networks, networks};

struct Tended {
    by: Arc<KnownBy>,
    bases: Vec<String>,
}

type Table = Mutex<HashMap<[u8; 32], Tended>>;

#[cfg(not(any(test, feature = "test-support")))]
fn table() -> &'static Table {
    static TENDED: std::sync::OnceLock<Table> = std::sync::OnceLock::new();
    TENDED.get_or_init(Table::default)
}

#[cfg(any(test, feature = "test-support"))]
fn table() -> &'static Table {
    thread_local! {
        static TENDED: &'static Table = Box::leak(Box::<Table>::default());
    }
    TENDED.with(|tended| *tended)
}

fn tended() -> MutexGuard<'static, HashMap<[u8; 32], Tended>> {
    table()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Has what is signed at each node of `records` name a block of the computers its network is known by.
pub fn tend(records: &[NetworkRecord]) {
    let mut tended = tended();
    let mut before = std::mem::take(&mut *tended);
    for record in records {
        let known = record.genesis.zip(seated_of(record));
        let Some((genesis, seated)) = known else {
            continue;
        };
        let was = before.remove(&genesis);
        let (by, held_at) = was.map(|was| (was.by, was.bases)).unzip();
        let same = by.filter(|by| by.seated().validators == seated.validators);
        let by = same.unwrap_or_else(|| {
            let moved = move |trust: &Trust| note_seated(genesis, trust);
            Arc::new(KnownBy::new(seated, Box::new(moved)))
        });
        let bases: Vec<String> = record.nodes.iter().map(|node| node.url.clone()).collect();
        let left = held_at.unwrap_or_default();
        for base in left.iter().filter(|base| !bases.contains(base)) {
            known_by::let_go(base);
        }
        for base in &bases {
            known_by::hold(base, by.clone());
        }
        tended.insert(genesis, Tended { by, bases });
    }
    let bases = |tended: &HashMap<_, Tended>| -> Vec<String> {
        (tended.values())
            .flat_map(|network| network.bases.clone())
            .collect()
    };
    let held = bases(&tended);
    for base in bases(&before).iter().filter(|base| !held.contains(base)) {
        known_by::let_go(base);
    }
}

pub fn seated_of(record: &NetworkRecord) -> Option<Trust> {
    read(record.seated.as_deref()?)
}

pub fn card_of(record: &NetworkRecord) -> Option<Card> {
    read(record.by_link.card.as_deref()?)
}

/// What a later build kept here may say more than this one reads.
fn read<T: borsh::BorshDeserialize>(kept: &str) -> Option<T> {
    abi::open::read(&hex_decode(kept).ok()?)
}

fn kept<T: borsh::BorshSerialize>(said: &T) -> String {
    hex_encode(&abi::encode(said))
}

fn note_seated(genesis: [u8; 32], trust: &Trust) {
    let seated = kept(trust);
    edit_networks(move |records| {
        if let Some(record) = of_genesis(records, &genesis) {
            record.seated = Some(seated.clone());
        }
    });
}

fn of_genesis<'a>(
    records: &'a mut [NetworkRecord],
    genesis: &[u8; 32],
) -> Option<&'a mut NetworkRecord> {
    (records.iter_mut()).find(|record| record.genesis.as_ref() == Some(genesis))
}

/// A computer of the network of `genesis` gave `card`: it is that network's where it names the computers this device
/// knows the network by, whom it names itself where the device knows none. A computer says nothing here of a network it
/// was not asked as, since anybody can sign a card of any network.
pub fn note_card(genesis: &[u8; 32], card: &Card) {
    if card.founding.genesis() != *genesis {
        return;
    }
    let genesis = *genesis;
    let is_news = (networks().iter())
        .find(|record| record.genesis == Some(genesis))
        .is_some_and(|record| says_more(record, card));
    if !is_news {
        return;
    }
    let card = card.clone();
    edit_networks(move |records| {
        let of_it = of_genesis(records, &genesis);
        if let Some(record) = of_it.filter(|record| says_more(record, &card)) {
            takes(record, &card, &card.seated);
        }
    });
}

fn says_more(record: &NetworkRecord, card: &Card) -> bool {
    let known_by = seated_of(record);
    let names_others = (known_by.as_ref()).is_some_and(|seated| seated.set() != card.seated.set());
    if names_others {
        return false;
    }
    let held = card_of(record);
    let as_before = held.is_some_and(|held| {
        held.anyone_joins == card.anyone_joins
            && held.coordinators == card.coordinators
            && held.computer == card.computer
            && held.seated.set() == card.seated.set()
    });
    known_by.is_none() || !as_before
}

pub(super) fn takes(record: &mut NetworkRecord, card: &Card, seated: &Trust) {
    record.by_link.card = Some(kept(card));
    record.seated = Some(kept(seated));
}

#[cfg(test)]
mod tests;
