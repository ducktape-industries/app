//! What a push wakes this device with: the records the registrar alone keeps, one per network it
//! enrolled with, and each network's shown mark the notice handler alone moves (`woken`): a wake's
//! sealed locator opened against the records and its notice worded from that network (`compose`).
mod compose;

pub use compose::{Shown, compose};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};

pub const RECORDS: &str = "push-wakes";

/// What a wake from one network is opened and its notice read with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub url: String,
    pub network: String,
    pub chain: String,
    pub account: u64,
    pub key: Vec<u8>,
    pub generation: u64,
    pub locator: [u8; 32],
    pub reader: [u8; 32],
}

pub trait Items {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String>;
    fn set(&self, name: &str, value: &[u8]) -> Result<(), String>;
}

pub fn records(kept: Option<&[u8]>) -> Result<Vec<Record>, serde_json::Error> {
    kept.map_or_else(|| Ok(Vec::new()), serde_json::from_slice)
}

pub fn bytes(records: &[Record]) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(records)
}

pub fn kept(mut records: Vec<Record>, record: Record) -> Vec<Record> {
    records.retain(|kept| kept.chain != record.chain);
    records.push(record);
    records
}

pub fn without(mut records: Vec<Record>, chain: &str) -> Vec<Record> {
    records.retain(|kept| kept.chain != chain);
    records
}

pub fn open<'a>(records: &'a [Record], wake: &str) -> Option<(&'a Record, u64)> {
    let sealed = URL_SAFE_NO_PAD.decode(wake).ok()?;
    records.iter().find_map(|record| {
        let pending = delivery::Pending::from_seed(record.locator);
        push::devices::Locator::open(
            pending,
            &sealed,
            record.network.as_bytes(),
            record.account,
            &record.key,
            record.generation,
        )
        .map(|change| (record, change))
    })
}

pub fn shown_item(chain: &str) -> String {
    format!("push-shown:{chain}")
}

pub fn through(kept: Option<&[u8]>) -> u64 {
    kept.and_then(|kept| <[u8; 8]>::try_from(kept).ok())
        .map_or(0, u64::from_le_bytes)
}

pub fn later(kept: Option<&[u8]>, change: u64) -> Option<[u8; 8]> {
    (change > through(kept)).then_some(change.to_le_bytes())
}

pub async fn woken(items: &dyn Items, wake: &str) -> Option<Shown> {
    let records = records(items.get(RECORDS).ok()?.as_deref()).ok()?;
    let (record, change) = open(&records, wake)?;
    let shown = compose(record, change).await.ok()??;
    drop(mark(items, &record.chain, change));
    Some(shown)
}

fn mark(items: &dyn Items, chain: &str, change: u64) -> Result<(), String> {
    let item = shown_item(chain);
    match later(items.get(&item)?.as_deref(), change) {
        Some(through) => items.set(&item, &through),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use push::devices::{Device, Registration};
    use std::cell::RefCell;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Kept(RefCell<HashMap<String, Vec<u8>>>);

    impl Items for Kept {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
            Ok(self.0.borrow().get(name).cloned())
        }

        fn set(&self, name: &str, value: &[u8]) -> Result<(), String> {
            self.0.borrow_mut().insert(name.to_owned(), value.to_vec());
            Ok(())
        }
    }

    fn record(chain: &str, seed: u8) -> Record {
        Record {
            url: format!("https://{chain}.example"),
            network: format!("{chain}-network"),
            chain: chain.to_owned(),
            account: 7,
            key: vec![seed; 32],
            generation: 2,
            locator: [seed; 32],
            reader: [seed ^ 0xff; 32],
        }
    }

    fn sealed_to(record: &Record, generation: u64, change: u64) -> String {
        let device = Device {
            key: record.key.clone(),
            registration: Registration {
                generation,
                sender: [9; 32],
                order: 1,
                sealed: Vec::new(),
            },
        };
        let letter = device.locator(record.network.as_bytes(), record.account, change);
        let recipient = delivery::Pending::from_seed(record.locator).recipient();
        let seeds = delivery::Seeds {
            ephemeral: [3; 32],
            file_key: [4; 16],
            nonce: [5; 16],
        };
        let Ok(sealed) = delivery::seal(recipient, &seeds, &letter) else {
            panic!("the locator did not seal");
        };
        URL_SAFE_NO_PAD.encode(sealed)
    }

    #[test]
    fn a_wake_opens_under_the_record_it_was_sealed_to() {
        let records = vec![record("a", 1), record("b", 2)];
        let wake = sealed_to(&records[1], 2, 41);
        assert_eq!(open(&records, &wake), Some((&records[1], 41)));
    }

    #[test]
    fn a_wake_of_another_generation_or_not_a_wake_opens_under_none() {
        let records = vec![record("a", 1)];
        assert_eq!(open(&records, &sealed_to(&records[0], 3, 41)), None);
        assert_eq!(open(&records, "not a wake"), None);
        assert_eq!(open(&[], &sealed_to(&records[0], 2, 41)), None);
    }

    #[test]
    fn keeping_a_record_replaces_its_chain_alone() {
        let moved = Record {
            key: vec![5; 32],
            ..record("a", 1)
        };
        let records = kept(vec![record("a", 1), record("b", 2)], moved.clone());
        assert_eq!(records, vec![record("b", 2), moved]);
        assert_eq!(
            without(records, "b"),
            vec![Record {
                key: vec![5; 32],
                ..record("a", 1)
            }]
        );
    }

    #[test]
    fn a_shown_mark_moves_forward_only_and_reads_back() {
        assert_eq!(through(None), 0);
        let Some(nine) = later(None, 9) else {
            panic!("a first mark did not move");
        };
        assert_eq!(through(Some(&nine)), 9);
        assert_eq!(later(Some(&nine), 4), None);
        assert_eq!(later(Some(&nine), 9), None);
        assert_eq!(
            later(Some(&b"not a mark"[..]), 3).map(|kept| through(Some(&kept))),
            Some(3)
        );
        assert_ne!(shown_item("a"), shown_item("b"));
        assert_ne!(shown_item("a"), RECORDS);
    }

    #[test]
    fn marking_moves_its_own_network_s_item_and_leaves_the_records() {
        let kept = Kept::default();
        let records = bytes(&[record("a", 1)]).unwrap_or_default();
        assert_eq!(kept.set(RECORDS, &records), Ok(()));
        assert_eq!(mark(&kept, "a", 9), Ok(()));
        assert_eq!(mark(&kept, "a", 4), Ok(()));
        assert_eq!(mark(&kept, "b", 2), Ok(()));
        let read = |chain: &str| through(kept.get(&shown_item(chain)).ok().flatten().as_deref());
        assert_eq!((read("a"), read("b")), (9, 2));
        assert_eq!(kept.get(RECORDS), Ok(Some(records)));
    }

    #[test]
    fn records_read_back_as_they_were_kept() {
        let records = vec![record("a", 1), record("b", 2)];
        let Ok(kept) = bytes(&records) else {
            panic!("the records did not encode");
        };
        assert_eq!(super::records(Some(&kept)).ok(), Some(records));
        assert_eq!(super::records(None).ok(), Some(Vec::new()));
        assert!(super::records(Some(b"[{")).is_err());
    }
}
