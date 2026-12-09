use super::Held;
use std::collections::HashMap;

const NAME: &str = "view-secret:t:aa01:browser:sync_2fdevice";

fn holding(value: &[u8]) -> Held {
    Held::loaded(HashMap::from([(NAME.to_owned(), value.to_vec())]))
}

#[test]
fn a_get_answers_the_newest_set_while_an_earlier_one_lands() {
    let mut held = Held::default();
    let first = held.set(NAME, Some(b"a".to_vec()));
    let second = held.set(NAME, Some(b"b".to_vec()));
    held.landed(NAME, first, Some(b"a".to_vec()));
    assert_eq!(held.get(NAME), Some(b"b".to_vec()));
    held.landed(NAME, second, Some(b"b".to_vec()));
    assert_eq!(held.get(NAME), Some(b"b".to_vec()));
}

#[test]
fn a_removal_stays_removed_while_the_write_before_it_lands() {
    let mut held = Held::default();
    let kept = held.set(NAME, Some(b"a".to_vec()));
    let removed = held.set(NAME, None);
    held.landed(NAME, kept, Some(b"a".to_vec()));
    assert_eq!(held.get(NAME), None);
    held.landed(NAME, removed, None);
    assert_eq!(held.get(NAME), None);
}

#[test]
fn another_tabs_value_read_under_a_pending_set_is_answered_only_once_nothing_is_pending() {
    let mut held = holding(b"old");
    let ours = held.set(NAME, Some(b"ours".to_vec()));
    held.read(NAME, Some(b"theirs".to_vec()));
    assert_eq!(held.get(NAME), Some(b"ours".to_vec()));
    held.landed(NAME, ours, Some(b"ours".to_vec()));
    assert_eq!(held.get(NAME), Some(b"ours".to_vec()));
    held.read(NAME, Some(b"theirs".to_vec()));
    assert_eq!(held.get(NAME), Some(b"theirs".to_vec()));
    held.read(NAME, None);
    assert_eq!(held.get(NAME), None);
}

#[test]
fn a_set_that_fails_to_land_leaves_what_landed() {
    let mut held = holding(b"old");
    let failed = held.set(NAME, Some(b"new".to_vec()));
    assert_eq!(held.get(NAME), Some(b"new".to_vec()));
    held.done(NAME, failed);
    assert_eq!(held.get(NAME), Some(b"old".to_vec()));
}

#[test]
fn an_earlier_set_failing_keeps_a_later_one_pending() {
    let mut held = holding(b"old");
    let failed = held.set(NAME, Some(b"a".to_vec()));
    held.set(NAME, Some(b"b".to_vec()));
    held.done(NAME, failed);
    assert_eq!(held.get(NAME), Some(b"b".to_vec()));
}
