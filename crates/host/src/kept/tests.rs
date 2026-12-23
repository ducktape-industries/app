//! A keeper's file: what one launch keeps for each network the next reads back, a record equal to
//! the one kept is not written again, and a file that does not read is set aside.
use super::Keeper;
use noded_client::fs::settled;

fn words(said: &[&str]) -> Vec<String> {
    said.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn what_one_launch_keeps_for_each_network_the_next_reads_back() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("kept.json");
    let mut kept = Keeper::<Vec<String>>::at(path.clone());
    kept.keep("one#01010101", words(&["first"]));
    kept.keep("one#01010101", words(&["second"]));
    kept.keep("two#02020202", words(&["other"]));
    settled();
    let read = Keeper::<Vec<String>>::at(path.clone());
    assert_eq!(
        read.of("one#01010101"),
        Some(&words(&["second"])),
        "the newest record is the one kept"
    );
    assert_eq!(read.of("two#02020202"), Some(&words(&["other"])));
    assert_eq!(read.of("three#03030303"), None);

    std::fs::remove_file(&path).expect("removed");
    kept.keep("two#02020202", words(&["other"]));
    settled();
    assert!(
        !path.exists(),
        "a record equal to the one kept was written again"
    );
}

#[test]
fn a_record_reads_back_before_the_device_has_written_it() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("kept.json");
    let writes = crate::disk::beside(&path, "lock");
    let held = crate::contract::os().disk().hold(&writes);
    let held = futures::executor::block_on(held).expect("held");
    let mut kept = Keeper::<Vec<String>>::at(path.clone());
    kept.keep("one#01010101", words(&["older"]));
    kept.keep("one#01010101", words(&["newest"]));
    let read = Keeper::<Vec<String>>::at(path.clone());
    assert_eq!(read.of("one#01010101"), Some(&words(&["newest"])));
    assert!(!path.exists(), "written past the instance that holds it");
    drop(held);
    settled();
    let kept: crate::disk::Records =
        serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("records");
    assert_eq!(kept["one#01010101"][0], "newest");
}

#[test]
fn a_file_that_does_not_read_is_set_aside_and_nothing_is_read_from_it() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("kept.json");
    std::fs::write(&path, b"not a record").expect("written");
    let read = Keeper::<Vec<String>>::at(path.clone());
    assert_eq!(read.of("one#01010101"), None);
    settled();
    assert!(
        dir.path().join("kept.json.bad").exists(),
        "the unreadable file was not set aside"
    );
    assert!(!path.exists());
}

#[test]
fn a_forgotten_network_is_gone_from_the_next_read_and_the_rest_are_listed() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("kept.json");
    let mut kept = Keeper::<Vec<String>>::at(path.clone());
    kept.keep("one#01010101", words(&["first"]));
    kept.keep("two#02020202", words(&["other"]));
    kept.forget("one#01010101");
    kept.forget("three#03030303");
    settled();
    let read = Keeper::<Vec<String>>::at(path);
    let listed: Vec<String> = read.records().map(|(chain, _)| chain.to_owned()).collect();
    assert_eq!(listed, ["two#02020202"]);
}

#[test]
fn a_keeper_says_whether_its_file_was_there() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("kept.json");
    let mut kept = Keeper::<Vec<String>>::at(path.clone());
    assert!(!kept.found(), "a file never written was found");
    kept.keep("one#01010101", words(&["first"]));
    settled();
    assert!(
        Keeper::<Vec<String>>::at(path).found(),
        "a file written was not found"
    );
}
