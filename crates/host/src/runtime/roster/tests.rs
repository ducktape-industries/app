//! When a network reads its roster again: a head that reaches a due change, and a read asked for
//! while one is in flight.
use super::*;

#[test]
fn a_head_reads_the_roster_again_only_once_a_scheduled_change_is_due() {
    let network = Network::new();
    network.roster.bound().due = Due::Never;
    network.head_reached(5);
    assert_eq!(network.checked(), 0);
    network.roster.bound().due = Due::At(7);
    network.head_reached(5);
    assert_eq!(network.checked(), 0);
    network.head_reached(6);
    assert_eq!(network.checked(), 1);
    network.roster.bound().due = Due::Unknown;
    network.head_reached(6);
    assert_eq!(network.checked(), 2);
}

#[test]
fn a_view_no_node_could_give_is_asked_for_again_at_the_next_block() {
    let network = Network::new();
    let asks_again_after = |failure: Failure| {
        network.roster.bound().due = Due::Never;
        let load = Load {
            program: "roster-tests-unreached",
            seat: Mounted::seat(),
            generation: 0,
            asked_of: lock(&network.connection).clone(),
            code: None,
        };
        load.land(|_, _| {
            Err(crate::runtime::seat::Unloaded {
                hash: None,
                failure,
            })
        });
        network.roster.due(5)
    };
    assert!(asks_again_after(Failure::Unreachable(
        noded_client::words::own("no route")
    )));
    assert!(!asks_again_after(Failure::NotHeld), "the node answered");
    assert!(!asks_again_after(Failure::Refused(
        noded_client::words::own("not a view")
    )));
}

#[test]
fn a_view_its_node_let_go_of_waits_for_the_nodes_own_list() {
    let program = "roster-tests-let-go";
    let code = [7; 32];
    let never_opened_here = Slot::Faced;
    for stands in [Slot::Loading, never_opened_here] {
        let network = Network::new();
        let kept = crate::backend::views::Program {
            name: program.into(),
            code: abi::BlobId::Sha256(code),
            bare: true,
        };
        network.roster.lock().push(kept);
        let seat = Mounted::seat();
        lock(&seat).slot = stands;
        lock(&network.seats).insert((program, 0), seat.clone());
        let asks = || {
            let mut locked = lock(&seat);
            locked.listed();
            let load = Load {
                program,
                seat: seat.clone(),
                generation: locked.start(),
                asked_of: lock(&network.connection).clone(),
                code: Some((abi::BlobId::Sha256(code), true)),
            };
            drop(locked);
            load.land(|_, _| {
                Err(crate::runtime::seat::Unloaded {
                    hash: None,
                    failure: Failure::NotHeld,
                })
            });
        };
        asks();
        assert!(
            lock(&seat).slot.loading(),
            "a kept list's code is no word of the node's"
        );
        assert!(
            lock(&seat).reload_due(true, true, Some(code)),
            "the node's list asks for it again, whichever code it names"
        );
        let unread = Failure::Unreachable(noded_client::words::own("no route"));
        network.roster.read_failed(&network.seats, unread.clone());
        assert!(
            matches!(&lock(&seat).slot, Slot::Failed(why) if *why == unread),
            "no list is coming, and nothing says so"
        );
        network.roster.bound().listed = Listed::Read;
        asks();
        assert!(
            matches!(&lock(&seat).slot, Slot::Failed(Failure::NotHeld)),
            "the node lists code it does not hold"
        );
    }
}

/// A deployment whose answer broke off on its way, as it does where a computer falls asleep under
/// it: the notifier it could not give runs from the next block on.
#[test]
fn a_notifier_no_node_could_give_starts_at_the_next_block() {
    use crate::runtime::notifier::tests::{blob_carrying, mention, notifier_posting};
    use crate::runtime::seat::tests::{FakeNode, blob_id};

    let program = "roster-tests-notifier-cut-off";
    let blob = blob_carrying(&notifier_posting("Cut off", "notify,", &mention()));
    let entry = ::programs::Entry {
        program: program.into(),
        code: blob_id(&blob),
        params: Vec::new(),
    };
    let code = entry.code;
    let listed = crate::backend::views::Program {
        name: program.into(),
        code,
        bare: false,
    };
    let node = FakeNode::new(vec![entry], Vec::new(), vec![blob]).by_section();
    let (network, asked_of) = (&node.network, &node.asked_of);
    let sections = asked_of.components.clone().unwrap();
    let indexed = async {
        let signer = asked_of.signer();
        sections.indexed(&code, &asked_of.network, &*signer).await
    };
    handle().block_on(indexed).unwrap();
    network.roster.bound().due = Due::Never;

    let starts = |programs: &[crate::backend::views::Program]| {
        let starting = network.notifiers.starting(asked_of, programs);
        handle().block_on(starting.expect("nothing to start"));
    };
    node.cuts_ranges_off(true);
    starts(&[listed]);
    assert_eq!(network.notifiers.running(), [""; 0], "nothing runs for it");
    let asked = node.lengths_read_of(&code).len();
    assert_eq!(asked, 1, "a start asks once for what does not come");
    assert!(network.roster.due(5), "the next block asks for it again");

    node.cuts_ranges_off(false);
    let read = read_roster(asked_of.clone(), &network.roster, &network.seats);
    starts(&handle().block_on(read).unwrap());
    assert_eq!(network.notifiers.running(), [program]);
}

/// The id a program's code was written as is read with the list, and kept with it for a start that reaches no node.
#[test]
fn a_program_is_found_by_the_id_its_code_was_written_as_and_still_with_no_node() {
    use crate::runtime::notifier::tests::blob_of_section;
    use crate::runtime::seat::tests::{FakeNode, blob_id};
    use program::requires;

    let written_as = "ducktape-industries/forge";
    let stated = requires::Stated {
        id: Some(written_as.into()),
        ..Default::default()
    };
    let blob = blob_of_section(requires::SECTION, &requires::write(&stated));
    let entry = ::programs::Entry {
        program: "forge".into(),
        code: blob_id(&blob),
        params: Vec::new(),
    };
    let node = FakeNode::new(vec![entry], Vec::new(), vec![blob]).by_section();
    let (network, asked_of) = (&node.network, &node.asked_of);
    handle()
        .block_on(read_roster(
            asked_of.clone(),
            &network.roster,
            &network.seats,
        ))
        .unwrap();
    assert_eq!(network.roster.named(written_as), "forge");

    let started = Roster::default();
    handle().block_on(list_recalled(asked_of, &started, &network.seats));
    assert_eq!(started.named(written_as), "forge");
}

#[test]
fn a_read_asked_for_while_one_is_in_flight_follows_it() {
    let reads = RosterReads::default();
    assert!(reads.asked(1));
    assert!(!reads.asked(1));
    assert!(!reads.asked(1));
    assert!(reads.ended(1));
    assert!(reads.asked(1));
    assert!(!reads.ended(1));
    assert!(reads.asked(1));
}

#[test]
fn a_new_connect_waits_for_no_read_of_the_node_before() {
    let reads = RosterReads::default();
    assert!(reads.asked(1));
    assert!(!reads.asked(1));
    assert!(reads.asked(2), "the node before may never answer");
    assert!(!reads.ended(1), "what it was asked again is over with it");
    assert!(reads.under_way());
    assert!(!reads.asked(1));
    assert!(!reads.ended(2));
    assert!(!reads.under_way());
}

/// Until a read ended the roster doesn't know what is due next, and every block finds it due.
#[test]
fn a_block_that_comes_while_the_roster_is_read_asks_for_no_read_beside_it() {
    let network = Network::new();
    assert!(network.reads.asked(0));
    network.head_reached(5);
    assert_eq!(network.checked(), 0);
    network.reads.ended(0);
    network.head_reached(6);
    assert_eq!(network.checked(), 1);
}

#[test]
fn a_network_asked_twice_for_its_roster_reads_it_twice_and_again_when_asked_again() {
    let node = crate::runtime::seat::tests::FakeNode::new(Vec::new(), Vec::new(), Vec::new());
    node.network.deployments_checked();
    node.network.deployments_checked();
    node.wait_for_schedule_asks(2);
    node.network.deployments_checked();
    node.wait_for_schedule_asks(3);
}

#[tokio::test]
async fn a_listed_view_is_read_from_its_node_bare_or_out_of_its_program() {
    use crate::runtime::notifier::tests::blob_carrying;
    use crate::runtime::seat::tests::{FakeNode, blob_id};

    let view = b"roster-tests: a view that lays Spotlight out".to_vec();
    let program = blob_carrying(&view);
    let held = vec![view.clone(), program.clone()];
    let node = FakeNode::new(Vec::new(), Vec::new(), held);
    for code in [(blob_id(&view), true), (blob_id(&program), false)] {
        let (read, _) = node.network.view_code(code).await.unwrap().unwrap();
        assert_eq!(&*read, &view[..]);
    }
    node.let_one_go();
    let unheld = node.network.view_code((blob_id(b"held nowhere"), true));
    assert!(unheld.await.is_err());
    let unconnected = Network::new()
        .view_code((blob_id(b"asked of no node"), true))
        .await;
    assert!(matches!(
        unconnected,
        Err(crate::backend::blobs::Fetch::Unreachable(_))
    ));
}
