//! How long a left state lasts: until an instance took it up, and past the run that kept it only sealed, of a view that
//! keeps a person's words nowhere else. What an older build left is sealed by a start and given back at its place.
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

pub(crate) fn waits_sealed(path: &Path) -> bool {
    former::sealed_copy(path).exists()
}

fn the_app_starts_again(path: &Path) {
    settled();
    lock(states()).remove(path);
    lock(closes()).remove(path);
    former::a_run_begins_at(path);
    settle_former_runs();
    settled();
}

fn a_pane_closed(path: &Path, wire: &str, words: &[u8]) {
    leaves(&Close::of_a_pane(path.to_owned(), wire), words);
    settled();
}

fn leaves(close: &Close, words: &[u8]) {
    let to = close.leaves().expect("the last to close there");
    to.keep(words.to_vec());
}

pub(crate) fn a_pane_left(path: PathBuf, state: &[u8]) {
    leaves(&Close::of_a_pane(path, "95"), state);
}

/// A view goes on after its pane closed, for as long as something asked of it is under way.
#[test]
fn what_a_view_leaves_once_it_is_done_goes_by_when_its_pane_closed() {
    for wire in ["94", "95"] {
        let connection = on_a_network();
        let path = path_on(&connection);
        let goes_on = Close::of_a_pane(path.clone(), wire);
        a_pane_closed(&path, wire, b"the newer pane's");
        assert!(goes_on.leaves().is_none(), "{wire}");
        let left = found_on(&connection).expect("the newer pane's state");
        assert_eq!(left.state, b"the newer pane's", "{wire}");
        left.taken_up();
        assert!(goes_on.leaves().is_none(), "{wire}");
    }
}

/// Asked for before another pane closed there, landed after.
#[test]
fn a_state_on_its_way_as_another_pane_closes_gives_way_to_that_ones() {
    let connection = on_a_network();
    let path = path_on(&connection);
    let coming = Close::of_a_pane(path.clone(), "94").leaves();
    a_pane_closed(&path, "94", WORDS);
    coming
        .expect("nobody else closed yet")
        .keep(b"older".to_vec());
    settled();
    assert_eq!(found_on(&connection).expect("a state").state, WORDS);
    the_app_starts_again(&path);
    assert_eq!(found_on(&connection).expect("a sealed one").state, WORDS);
}

#[test]
fn words_left_while_their_view_goes_on_are_one_panes_alone() {
    let connection = on_a_network();
    let path = path_on(&connection);
    let goes_on = Close::of_a_pane(path.clone(), "94");
    leaves(&goes_on, WORDS);
    leaves(&goes_on, b"as it went on");
    settled();
    let left = found_on(&connection).expect("the words it left");
    assert_eq!(left.state, b"as it went on");
    left.taken_up();
    assert!(goes_on.leaves().is_none(), "another pane has them");
    settled();
    assert!(found_on(&connection).is_none());
}

#[test]
fn a_view_from_before_level_95_opens_after_a_restart_with_what_its_closed_pane_left() {
    for wire in ["94", ""] {
        let connection = on_a_network();
        let path = path_on(&connection);
        a_pane_closed(&path, wire, WORDS);
        let same_run = found_on(&connection).expect("a state of this run");
        assert_eq!(same_run.state, WORDS);
        the_app_starts_again(&path);
        assert!(!path.exists(), "it still lies there as it was");
        let sealed = std::fs::read(former::sealed_copy(&path)).expect("a sealed copy");
        assert!(!sealed.windows(WORDS.len()).any(|at| at == WORDS));
        let left = found_on(&connection).expect("the words only that state holds");
        assert_eq!(left.state, WORDS);
        left.taken_up();
        left.ended();
        settled();
        assert!(!waits_sealed(&path));
        assert!(found_on(&connection).is_none());
    }
}

#[test]
fn a_view_from_level_95_on_leaves_nothing_past_the_run() {
    let connection = on_a_network();
    let path = path_on(&connection);
    a_pane_closed(&path, "95", WORDS);
    assert!(found_on(&connection).is_some());
    assert!(!waits_sealed(&path));
    the_app_starts_again(&path);
    assert!(!path.exists());
    assert!(found_on(&connection).is_none());
}

#[test]
fn what_an_older_views_pane_left_ends_with_the_pane_that_opens_it_in_the_same_run() {
    let connection = on_a_network();
    let path = path_on(&connection);
    a_pane_closed(&path, "94", WORDS);
    let left = found_on(&connection).expect("a state of this run");
    left.taken_up();
    left.ended();
    the_app_starts_again(&path);
    assert!(!waits_sealed(&path));
    assert!(found_on(&connection).is_none());
}

#[test]
fn a_place_an_older_views_pane_left_again_waits_with_the_newer_state() {
    let connection = on_a_network();
    let path = path_on(&connection);
    an_older_build_left(&path, WORDS);
    settle_former_runs();
    a_pane_closed(&path, "94", b"the newer");
    let same_run = found_on(&connection).expect("a state of this run");
    assert_eq!(same_run.state, b"the newer");
    the_app_starts_again(&path);
    let left = found_on(&connection).expect("the newer state");
    assert_eq!(left.state, b"the newer");
}

#[test]
fn what_no_key_store_can_seal_as_a_pane_closes_waits_as_it_was() {
    let connection = on_a_network();
    let path = path_on(&connection);
    let no_store = Err(KeyRefusal::NoStore(Phrase::as_is("no key store")));
    former::keep_closed(no_store, &path, WORDS).expect("a copy as it was");
    assert!(!waits_sealed(&path));
    let left = found_on(&connection).expect("what the closed pane left");
    assert_eq!(left.state, WORDS);
}

#[test]
fn a_state_whose_pane_closed_before_it_drew_waits_as_long_as_whoever_left_it_had_it_wait() {
    let left_by: [fn(&Path); 3] = [
        |path| drop(an_older_build_left(path, WORDS)),
        |path| LeftFor::NextStart(path.to_owned()).keep(WORDS.to_vec()),
        |path| a_pane_closed(path, "94", WORDS),
    ];
    for leave in left_by {
        let connection = on_a_network();
        let path = path_on(&connection);
        leave(&path);
        settled();
        for _ in 0..2 {
            let left = found_on(&connection).expect("words no pane showed");
            assert_eq!(left.state, WORDS);
            left.taken_up();
            left.closed_undrawn();
            the_app_starts_again(&path);
        }
        let left = found_on(&connection).expect("words no pane showed");
        assert_eq!(left.state, WORDS);
    }
}

#[test]
fn a_state_for_this_run_whose_pane_closed_before_it_drew_ends_with_the_run() {
    let connection = on_a_network();
    let path = path_on(&connection);
    a_pane_closed(&path, "95", WORDS);
    let left = found_on(&connection).expect("a state of this run");
    left.taken_up();
    left.closed_undrawn();
    assert!(found_on(&connection).is_some());
    the_app_starts_again(&path);
    assert!(found_on(&connection).is_none());
}

#[test]
fn what_stood_open_and_closed_before_it_drew_leaves_an_older_builds_copy_where_it_waits() {
    let connection = on_a_network();
    let path = path_on(&connection);
    an_older_build_left(&path, WORDS);
    LeftFor::NextStart(path.clone()).keep(b"as it stood".to_vec());
    the_app_starts_again(&path);
    let stood = found_on(&connection).expect("what stood open");
    stood.taken_up();
    stood.closed_undrawn();
    the_app_starts_again(&path);
    let stood = found_on(&connection).expect("what stood open");
    assert_eq!(stood.state, b"as it stood");
    stood.taken_up();
    let older = found_on(&connection).expect("what the older build left");
    assert_eq!(older.state, WORDS);
}

#[test]
fn a_newer_state_left_while_an_older_one_was_not_drawn_yet_opens_one_pane_alone() {
    let connection = on_a_network();
    let path = path_on(&connection);
    an_older_build_left(&path, WORDS);
    let older = found_on(&connection).expect("what the older build left");
    older.taken_up();
    a_pane_closed(&path, "94", b"the newer");
    older.closed_undrawn();
    let newer = found_on(&connection).expect("the newer state");
    assert_eq!(newer.state, b"the newer");
    newer.taken_up();
    settled();
    assert!(found_on(&connection).is_none(), "it opens a second pane");
}

#[test]
fn a_state_taken_up_leaves_the_disk_and_a_newer_one_stays() {
    let connection = on_a_network();
    let path = path_on(&connection);
    a_pane_left(path.clone(), b"the first");
    settled();
    let first = found_on(&connection).expect("the first state");
    assert_eq!(first.state, b"the first");
    a_pane_left(path.clone(), b"the second");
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
    a_pane_left(path.clone(), b"words");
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
    a_pane_left(path.clone(), WORDS);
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
    a_pane_left(path.clone(), b"the newer");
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
