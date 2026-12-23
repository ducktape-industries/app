//! A keeper's file: what one launch keeps for each network the next reads back, a record equal to
//! the one kept is not written again, a flush writes the newest at once, and a file that does not
//! read is set aside.
use super::{Keeper, Unwritten, lock};
use gpui_kit::TestAppContext;
use std::path::Path;
use std::sync::Arc;

fn words(said: &[&str]) -> Vec<String> {
    said.iter().map(|word| (*word).to_owned()).collect()
}

#[gpui_kit::test]
fn what_one_launch_keeps_for_each_network_the_next_reads_back(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("kept.json");
    let mut kept = Keeper::<Vec<String>>::at(path.clone());
    cx.update(|cx| {
        kept.keep("one#01010101", words(&["first"]), cx);
        kept.keep("one#01010101", words(&["second"]), cx);
        kept.keep("two#02020202", words(&["other"]), cx);
    });
    cx.run_until_parked();
    let read = Keeper::<Vec<String>>::at(path.clone());
    assert_eq!(
        read.of("one#01010101"),
        Some(&words(&["second"])),
        "the newest record is the one kept"
    );
    assert_eq!(read.of("two#02020202"), Some(&words(&["other"])));
    assert_eq!(read.of("three#03030303"), None);

    std::fs::remove_file(&path).expect("removed");
    cx.update(|cx| kept.keep("two#02020202", words(&["other"]), cx));
    cx.run_until_parked();
    assert!(
        !path.exists(),
        "a record equal to the one kept was written again"
    );

    cx.update(|cx| kept.keep("two#02020202", words(&["flushed"]), cx));
    kept.flush();
    let read = Keeper::<Vec<String>>::at(path.clone());
    assert_eq!(
        read.of("two#02020202"),
        Some(&words(&["flushed"])),
        "a flush writes the newest record before the write it queued runs"
    );
    cx.run_until_parked();
    let read = Keeper::<Vec<String>>::at(path.clone());
    assert_eq!(read.of("two#02020202"), Some(&words(&["flushed"])));
}

fn asked(unwritten: &Arc<Unwritten>, path: &Path, record: &str) -> std::thread::JoinHandle<()> {
    let one = ("one".to_owned(), Some(record.into()));
    lock(&unwritten.waiting).records.extend([one]);
    let (unwritten, path) = (unwritten.clone(), path.to_owned());
    std::thread::spawn(move || drop(unwritten.ask(&path)))
}

#[test]
fn a_record_changed_while_an_older_one_is_written_lands_after_it() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("kept.json");
    let writes = crate::disk::beside(&path, "lock");
    let held = crate::contract::os().disk().hold(&writes);
    let held = futures::executor::block_on(held).expect("held");
    let unwritten = Arc::<Unwritten>::default();
    let older = asked(&unwritten, &path, "older");
    while !lock(&unwritten.waiting).records.is_empty() {
        std::thread::yield_now();
    }
    assert!(
        unwritten.turn.try_lock().is_err(),
        "the next write may be asked before this one is"
    );
    let newest = asked(&unwritten, &path, "newest");
    drop(held);
    older.join().expect("written");
    newest.join().expect("written");
    let kept: crate::disk::Records =
        serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("records");
    assert_eq!(kept["one"], "newest", "the older record landed over it");
}

#[test]
fn a_file_that_does_not_read_is_set_aside_and_nothing_is_read_from_it() {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("kept.json");
    std::fs::write(&path, b"not a record").expect("written");
    let read = Keeper::<Vec<String>>::at(path.clone());
    assert_eq!(read.of("one#01010101"), None);
    assert!(
        dir.path().join("kept.json.bad").exists(),
        "the unreadable file was not set aside"
    );
    assert!(!path.exists());
}

#[gpui_kit::test]
fn a_forgotten_network_is_gone_from_the_next_read_and_the_rest_are_listed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("kept.json");
    let mut kept = Keeper::<Vec<String>>::at(path.clone());
    cx.update(|cx| {
        kept.keep("one#01010101", words(&["first"]), cx);
        kept.keep("two#02020202", words(&["other"]), cx);
        kept.forget("one#01010101", cx);
        kept.forget("three#03030303", cx);
    });
    cx.run_until_parked();
    let read = Keeper::<Vec<String>>::at(path);
    let listed: Vec<String> = read.records().map(|(chain, _)| chain.to_owned()).collect();
    assert_eq!(listed, ["two#02020202"]);
}

#[gpui_kit::test]
fn a_keeper_says_whether_its_file_was_there(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("kept.json");
    let mut kept = Keeper::<Vec<String>>::at(path.clone());
    assert!(!kept.found(), "a file never written was found");
    cx.update(|cx| kept.keep("one#01010101", words(&["first"]), cx));
    kept.flush();
    assert!(
        Keeper::<Vec<String>>::at(path).found(),
        "a file written was not found"
    );
}
