use finding::testkit::{self, FIRST, SECOND, founded_by};

use super::*;
use crate::backend::{RecentEndpoint, note_endpoint};

fn reached(url: &str, genesis: [u8; 32]) {
    let node = RecentEndpoint {
        url: url.into(),
        network: founded_by(FIRST).network,
        founded: 7,
        genesis: Some(genesis),
        signed_in: false,
    };
    note_endpoint(node, None);
}

fn held(url: &str) -> Option<Arc<KnownBy>> {
    tend(&networks());
    known_by::of(url)
}

#[test]
fn a_network_is_known_by_its_first_card_and_by_no_later_one_that_names_others() {
    const NODE: &str = "http://10.0.0.8:8080";
    let founding = founded_by(FIRST);
    reached(NODE, founding.genesis());
    assert!(held(NODE).is_none(), "nothing says who runs it yet");
    note_card(&founding.genesis(), &testkit::card(&founding, 1, FIRST, 1));
    let by = held(NODE).unwrap();
    assert_eq!(by.seated(), testkit::seated(1, FIRST));
    note_card(&founding.genesis(), &testkit::card(&founding, 2, SECOND, 5));
    assert_eq!(held(NODE).unwrap().seated(), testkit::seated(1, FIRST));
    let card = card_of(&networks()[0]).unwrap();
    assert_eq!(card.computer, testkit::computer(1));
}

#[test]
fn every_node_of_a_network_shares_what_it_is_known_by_until_it_is_another_networks() {
    const NODE: &str = "http://10.0.0.9:8080";
    const ITS_SECOND_ADDRESS: &str = "http://10.0.0.10:8080";
    let founding = founded_by(FIRST);
    reached(NODE, founding.genesis());
    reached(ITS_SECOND_ADDRESS, founding.genesis());
    note_card(&founding.genesis(), &testkit::card(&founding, 1, FIRST, 1));
    let by = held(NODE).unwrap();
    assert!(Arc::ptr_eq(&by, &held(ITS_SECOND_ADDRESS).unwrap()));
    note_seated(founding.genesis(), &testkit::seated(2, SECOND));
    let moved = held(NODE).unwrap();
    assert_eq!(moved.seated(), testkit::seated(2, SECOND));
    reached(ITS_SECOND_ADDRESS, [9; 32]);
    assert!(held(ITS_SECOND_ADDRESS).is_none());
    assert!(Arc::ptr_eq(&moved, &held(NODE).unwrap()));
}

#[test]
fn a_test_thread_signs_by_its_own_computers_at_an_address_another_one_holds_too() {
    const NODE: &str = "http://10.0.0.12:8080";
    let stands_there = || {
        let founding = founded_by(FIRST);
        reached(NODE, founding.genesis());
        note_card(&founding.genesis(), &testkit::card(&founding, 1, FIRST, 1));
        held(NODE).unwrap()
    };
    let mine = stands_there();
    std::thread::scope(|scope| {
        scope.spawn(stands_there);
    });
    assert!(Arc::ptr_eq(&mine, &known_by::of(NODE).unwrap()));
}

#[test]
fn a_computer_says_nothing_of_who_runs_a_network_it_was_not_asked_as() {
    const NODE: &str = "http://10.0.0.11:8080";
    let founding = founded_by(FIRST);
    reached(NODE, founding.genesis());
    let anybodys = testkit::card(&founding, 1, SECOND, 5);
    note_card(&[9; 32], &anybodys);
    assert!(held(NODE).is_none());
    note_card(&founding.genesis(), &testkit::card(&founding, 1, FIRST, 1));
    assert_eq!(held(NODE).unwrap().seated(), testkit::seated(1, FIRST));
}
