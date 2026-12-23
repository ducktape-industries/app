//! How long a left state lasts: until an instance took it up, and never past the run that kept it. What an older build
//! left is sealed by a start and given back at its place.
use std::path::Path;

use ducktape_locale::Phrase;
use futures::executor::block_on;

use super::*;
use crate::contract::KeyRefusal;
use crate::contract::testing::snapshot_to_disk_for_test;

const PROGRAM: &str = "conversations";
const PANE: u64 = 1;
const WORDS: &[u8] = b"what an older build left";

pub(crate) fn a_key_every_test_shares() {
    let kept = crate::secrets::keep(former::KEY, Some(vec![7; 32]));
    block_on(kept).expect("the test key store");
}

fn on_a_network() -> Connection {
    snapshot_to_disk_for_test(true);
    a_key_every_test_shares();
    let mut view = crate::runtime::kernel::tests::view();
    view.connection.chain = format!("states-net-{}", rand::random::<u64>());
    view.connection.clone()
}

fn path_on(connection: &Connection) -> PathBuf {
    located(connection, PROGRAM, "", &None).expect("a shell that keeps states on disk")
}

fn found_on(connection: &Connection) -> Option<Left> {
    block_on(found(connection, PROGRAM, PANE, &None))
}

fn written(path: &Path, words: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, words).unwrap();
}

pub(crate) fn an_older_build_left(path: &Path, words: &[u8]) -> PathBuf {
    let copy = former::beside(path, "left");
    written(&copy, words);
    copy
}

#[test]
fn a_state_taken_up_leaves_the_disk_and_a_newer_one_stays() {
    let connection = on_a_network();
    let path = path_on(&connection);
    keep(path.clone(), b"the first".to_vec());
    settled();
    let first = found_on(&connection).expect("the first state");
    assert_eq!(first.state, b"the first");
    keep(path.clone(), b"the second".to_vec());
    first.taken_up();
    settled();
    assert_eq!(std::fs::read(&path).unwrap(), b"the second");
    let second = found_on(&connection).expect("the second state");
    assert_eq!(second.state, b"the second");
    second.taken_up();
    settled();
    assert!(!path.exists());
    assert!(found_on(&connection).is_none());
}

#[test]
fn a_former_runs_state_is_never_taken_up() {
    let connection = on_a_network();
    written(&path_on(&connection), b"a former run's");
    assert!(found_on(&connection).is_none());
}

#[test]
fn a_state_nobody_came_back_for_is_gone_at_the_next_start() {
    let connection = on_a_network();
    let path = path_on(&connection);
    keep(path.clone(), b"words".to_vec());
    settled();
    assert!(path.exists());
    settle_former_runs();
    settled();
    assert!(!path.exists());
}

fn stood_open(path: &Path) -> PathBuf {
    former::beside(path, "open")
}

#[test]
fn what_stood_open_as_the_app_went_is_sealed_and_opens_the_next_starts_pane_once() {
    let connection = on_a_network();
    let path = path_on(&connection);
    LeftFor::NextStart(path.clone()).keep(WORDS.to_vec());
    settled();
    assert!(!path.exists(), "it lies there for this run too");
    let sealed = std::fs::read(stood_open(&path)).expect("a sealed copy");
    assert!(!sealed.windows(WORDS.len()).any(|at| at == WORDS));
    settle_former_runs();
    settled();
    assert!(waits(&connection, PROGRAM, PANE, &None));
    assert!(!waits(&connection, PROGRAM, 0, &None), "a spare took it");
    let left = found_on(&connection).expect("what stood open");
    assert_eq!(left.state, WORDS);
    left.taken_up();
    settled();
    assert!(!waits(&connection, PROGRAM, PANE, &None));
    assert!(stood_open(&path).exists(), "an app that ends now loses it");
    left.ended();
    settled();
    assert!(!stood_open(&path).exists());
}

#[test]
fn what_stood_open_opens_its_place_ahead_of_an_older_builds_copy_which_waits_for_the_next() {
    let connection = on_a_network();
    let path = path_on(&connection);
    an_older_build_left(&path, WORDS);
    LeftFor::NextStart(path.clone()).keep(b"as it stood".to_vec());
    settle_former_runs();
    settled();
    let stood = found_on(&connection).expect("what stood open");
    assert_eq!(stood.state, b"as it stood");
    stood.taken_up();
    assert!(waits(&connection, PROGRAM, PANE, &None));
    let older = found_on(&connection).expect("what the older build left");
    assert_eq!(older.state, WORDS);
}

#[test]
fn what_no_pane_started_from_waits_through_a_run_that_kept_another() {
    let connection = on_a_network();
    let path = path_on(&connection);
    LeftFor::NextStart(path.clone()).keep(WORDS.to_vec());
    settled();
    settle_former_runs();
    let elsewhere = located(&connection, PROGRAM, "a-room", &None).unwrap();
    LeftFor::NextStart(elsewhere).keep(b"as it stood".to_vec());
    settled();
    let left = found_on(&connection).expect("the pane it stood in never started");
    assert_eq!(left.state, WORDS);
}

#[test]
fn a_pane_that_has_not_started_waits_for_what_its_run_left_or_a_former_one_never_both() {
    let connection = on_a_network();
    let path = path_on(&connection);
    let waits = || of_this_run(&connection, PROGRAM, PANE, &None);
    assert_eq!(waits(), None);
    keep(path.clone(), WORDS.to_vec());
    assert_eq!(waits(), Some((path.clone(), WORDS.to_vec())));
    settled();
    assert_eq!(waits(), Some((path.clone(), WORDS.to_vec())));
    LeftFor::NextStart(path).keep(b"as it stood".to_vec());
    settled();
    assert_eq!(waits(), None);
}

#[test]
fn an_app_that_came_back_forgets_what_stood_open_and_not_what_an_older_build_left() {
    let connection = on_a_network();
    let path = path_on(&connection);
    an_older_build_left(&path, WORDS);
    settle_former_runs();
    LeftFor::NextStart(path.clone()).keep(b"as it stands".to_vec());
    app_came_back(path.clone());
    settled();
    assert!(!stood_open(&path).exists());
    let left = found_on(&connection).expect("what the older build left");
    assert_eq!(left.state, WORDS);
}

#[test]
fn a_start_seals_what_an_older_build_left_and_its_place_opens_with_it_once() {
    let connection = on_a_network();
    let path = path_on(&connection);
    let copy = an_older_build_left(&path, WORDS);
    settle_former_runs();
    settled();
    assert!(!copy.exists(), "it still lies there as it was");
    let sealed = std::fs::read(former::sealed_copy(&path)).expect("a sealed copy");
    assert!(!sealed.windows(WORDS.len()).any(|at| at == WORDS));
    let left = found_on(&connection).expect("what the older build left");
    assert_eq!(left.state, WORDS);
    left.taken_up();
    left.ended();
    settled();
    assert!(!former::sealed_copy(&path).exists());
    assert!(found_on(&connection).is_none());
}

#[test]
fn a_copy_no_key_store_can_seal_stays_and_its_place_opens_with_it() {
    let connection = on_a_network();
    let copy = an_older_build_left(&path_on(&connection), WORDS);
    let store = crate::runtime::store::device_store();
    let no_store = async { Err(KeyRefusal::NoStore(Phrase::as_is("no key store"))) };
    assert!(block_on(former::seal(&store, no_store)).is_err());
    assert!(copy.exists(), "the only copy of these words is gone");
    let left = found_on(&connection).expect("what the older build left");
    assert_eq!(left.state, WORDS);
}

#[test]
fn a_place_left_by_a_pane_that_never_showed_the_older_copy_still_opens_with_it() {
    let connection = on_a_network();
    let path = path_on(&connection);
    an_older_build_left(&path, WORDS);
    settle_former_runs();
    keep(path.clone(), b"the newer".to_vec());
    settled();
    let older = found_on(&connection).expect("what the older build left");
    assert_eq!(older.state, WORDS);
    older.taken_up();
    let newer = found_on(&connection).expect("the newer state");
    assert_eq!(newer.state, b"the newer");
    newer.taken_up();
    older.ended();
    newer.ended();
    settled();
    assert!(!former::sealed_copy(&path).exists());
    assert!(found_on(&connection).is_none());
}

#[test]
fn a_device_makes_its_key_once() {
    let name = "host-secret:left-made-once";
    let first = block_on(former::key_or_new(name)).unwrap();
    assert_eq!(block_on(former::key_or_new(name)).unwrap(), first);
}
