use super::*;
use ducktape_host::memory::{Group, Owned};

pub(super) fn bytes(name: &str) -> u64 {
    ducktape_host::memory::read(false)
        .owners
        .into_iter()
        .find(|owner| owner.group == Group::PreparedCode && owner.name == name)
        .unwrap()
        .bytes
}

#[test]
fn prepared_bytes_are_counted_once_until_the_last_holder_leaves() {
    let code = wat::parse_str(VIEW).unwrap();
    let hash = [71; 32];
    let budget = 4 << 16;
    let name = crate::file_name(&hash, budget);
    let held = || -> Vec<Owned> {
        ducktape_host::memory::read(false)
            .owners
            .into_iter()
            .filter(|owned| owned.group == Group::PreparedCode && owned.name == name)
            .collect()
    };
    let codes = Codes::default();
    let (first, _) = codes.prepare(None, &hash, &code, budget).unwrap();
    let (other, _) = codes.prepare(None, &hash, &code, budget).unwrap();
    assert!(Arc::ptr_eq(&first, &other));
    let reading = held();
    assert_eq!(reading.len(), 1);
    assert_eq!(reading[0].bytes, first.bytes().len() as u64);
    assert!(!reading[0].clean);
    assert_eq!(reading[0].resident, None);
    drop(first);
    assert_eq!(held().len(), 1);
    drop(other);
    assert!(held().is_empty());
}
