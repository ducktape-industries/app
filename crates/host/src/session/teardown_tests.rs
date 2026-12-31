use std::path::PathBuf;

use gpui_kit::{AppContext as _, Entity, TestAppContext};

use super::{Here, Phase, Teardown, TeardownState};
use crate::contract::testing::{
    computer_beside_a_silent_network, computer_for_test, computer_still_deleting_its_node,
    computer_that_keeps_its_node,
};
use crate::session::{HaloState, SessionState, Shared};
use crate::teardown::{
    AccountKeys, Chain, Counted, Ended, Ending, Link, Next, OnChain, Plan, Standing, Step, Told,
    Untold, Walk, What, Workspace,
};

const NODE: &str = "/home/p/.ducktape/nodes/1a2b3c4d";

fn ending() -> Chain {
    Chain {
        name: "ending".to_owned(),
        founded: 1,
        genesis: None,
    }
}

fn plan(chain: OnChain) -> Plan {
    Plan {
        network: ending(),
        chain,
        account: AccountKeys::Unneeded,
        node: Some(Workspace {
            path: PathBuf::from(NODE),
            bytes: 1,
            stays: false,
        }),
        places: Vec::new(),
        untold: Untold::default(),
    }
}

fn standing(counted: Counted) -> OnChain {
    let link = Link {
        id: 4,
        name: "pond-house".to_owned(),
        closed: false,
    };
    let links = match counted {
        Counted::Last => vec![link],
        Counted::Out | Counted::In | Counted::Awaited => Vec::new(),
    };
    OnChain::Read(Standing {
        counted,
        links: Ok(links),
        hears: Ok(None),
    })
}

fn planned(chain: OnChain) -> TeardownState {
    TeardownState {
        ends: Some(ending()),
        walk: Some(Ok(Walk::new(plan(chain)))),
        ..TeardownState::default()
    }
}

fn start(state: &mut TeardownState, at: usize) {
    state.walked(|walk| {
        assert!(walk.started(at).is_some(), "{at} is not next: {walk:?}");
    });
}

#[test]
fn the_phase_is_read_off_the_walk() {
    let mut state = TeardownState::default();
    assert_eq!(state.phase(), Phase::Closed);
    state.ends = Some(ending());
    assert_eq!(state.phase(), Phase::Reading);
    state = planned(standing(Counted::Last));
    assert_eq!(state.phase(), Phase::Confirming);
    state.walked(Walk::confirm);
    start(&mut state, 0);
    assert_eq!(state.phase(), Phase::Asking);
    state.walked(|walk| walk.told(0, Told::Waits(vec!["pond-house".to_owned()])));
    assert_eq!(state.phase(), Phase::Waiting);

    state = planned(standing(Counted::In));
    state.walked(Walk::confirm);
    start(&mut state, 0);
    assert_eq!(state.phase(), Phase::Asking);
    state.walked(|walk| walk.took(0, Ended::Done));
    start(&mut state, 1);
    assert_eq!(state.phase(), Phase::Running);
    state.walked(|walk| walk.told(1, Told::Waits(Vec::new())));
    assert_eq!(state.phase(), Phase::Waiting);
    state.walked(|walk| walk.told(1, Told::LetGo));
    assert_eq!(state.phase(), Phase::Running);
    state.walked(|walk| walk.took(1, Ended::Refused("silent".into())));
    assert_eq!(state.phase(), Phase::Ended);
    assert!(!state.all_gone());
}

#[test]
fn the_sheet_names_the_plans_ending_and_before_it_what_this_computer_told() {
    let here = |answered| {
        Some(Here {
            chain: ending(),
            answered,
        })
    };
    let mut state = TeardownState {
        here: here(None),
        ..TeardownState::default()
    };
    let offered = state.offered_for(&ending(), false);
    assert_eq!(offered, None, "offered before it was read");
    state.here = here(Some(Ok(Ending::Keys)));
    assert_eq!(state.offered_for(&ending(), false), Some(Ending::Keys));
    let other = Chain {
        name: "ending".to_owned(),
        founded: 2,
        genesis: None,
    };
    let offered = state.offered_for(&other, false);
    assert_eq!(offered, None, "offered on another chain");
    let unreached = state.offered_for(&other, true);
    assert_eq!(unreached, Some(Ending::Node), "a node kept here is offered");
    assert_eq!(state.ending(), Ending::Keys);
    state.walk = planned(standing(Counted::In)).walk;
    assert_eq!(state.ending(), Ending::Member, "the plan tells it apart");
}

#[gpui_kit::test]
fn a_halo_that_first_runs_here_is_told_among_what_goes(cx: &mut TestAppContext) {
    computer_for_test(None, Vec::new());
    let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
    shared.session.update(cx, |session, cx| {
        let in_hand = SessionState {
            network: ending().name,
            founded: ending().founded,
            ..session.get().clone()
        };
        session.seed(in_hand, cx);
    });
    cx.run_until_parked();
    let told = |cx: &mut TestAppContext| {
        let teardown = &shared.net.teardown;
        teardown.read_with(cx, |teardown, _| {
            teardown.get().offered_for(&ending(), false)
        })
    };
    assert_eq!(told(cx), Some(Ending::Keys));
    computer_for_test(None, vec![What::Halo(PathBuf::from("/home/p/halo"))]);
    shared.net.halo.update(cx, |halo, cx| {
        let runs = HaloState {
            key: Some("0c6f".to_owned()),
            ..HaloState::default()
        };
        halo.seed(runs, cx);
    });
    assert_eq!(told(cx), Some(Ending::Keys), "it stands while it is read");
    cx.run_until_parked();
    assert_eq!(told(cx), Some(Ending::Member));
}

fn teardown(cx: &mut TestAppContext) -> Entity<Teardown> {
    let session = cx.update(super::super::tests::session);
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    cx.new(|cx| Teardown::new(account, &session, cx))
}

#[gpui_kit::test]
fn a_node_that_did_not_go_stays_and_ends_the_walk(cx: &mut TestAppContext) {
    let computer = computer_that_keeps_its_node();
    let teardown = teardown(cx);
    teardown.update(cx, |teardown, cx| {
        teardown.seed(ending(), Walk::new(plan(OnChain::Unstarted)), cx);
        teardown.end(cx);
    });
    cx.run_until_parked();
    assert!(computer.removed().is_empty());
    teardown.read_with(cx, |teardown, _| {
        let walk = teardown.get().walk().expect("a walk");
        assert_eq!(walk.next(), Next::Refused);
    });
}

fn deleted_here(teardown: &Entity<Teardown>, cx: &mut TestAppContext) -> bool {
    teardown.update(cx, |teardown, cx| teardown.delete_here(cx));
    cx.run_until_parked();
    teardown.read_with(cx, |teardown, _| teardown.get().all_gone())
}

#[gpui_kit::test]
fn a_leave_the_network_never_answers_does_not_keep_the_node_here(cx: &mut TestAppContext) {
    let computer = computer_beside_a_silent_network();
    let teardown = teardown(cx);
    teardown.update(cx, |teardown, cx| {
        teardown.seed(ending(), Walk::new(plan(standing(Counted::In))), cx);
        teardown.end(cx);
    });
    cx.run_until_parked();
    let phase = teardown.read_with(cx, |teardown, _| teardown.get().phase());
    assert_eq!(phase, Phase::Asking);
    assert!(computer.removed().is_empty(), "deleted before the press");
    assert!(deleted_here(&teardown, cx));
    let gone = vec![Step::Node(PathBuf::from(NODE))];
    assert_eq!(computer.removed(), gone);
}

#[gpui_kit::test]
fn a_node_that_will_not_go_is_passed_once_the_person_says_so(cx: &mut TestAppContext) {
    let computer = computer_that_keeps_its_node();
    let teardown = teardown(cx);
    teardown.update(cx, |teardown, cx| {
        teardown.seed(ending(), Walk::new(plan(OnChain::Unstarted)), cx);
        teardown.delete_here(cx);
        teardown.end(cx);
    });
    cx.run_until_parked();
    let phase = teardown.read_with(cx, |teardown, _| teardown.get().phase());
    assert_eq!(phase, Phase::Ended);
    assert!(deleted_here(&teardown, cx));
    assert!(computer.removed().is_empty());
}

#[gpui_kit::test]
fn nothing_offers_a_way_past_a_node_while_this_computer_deletes_it(cx: &mut TestAppContext) {
    computer_still_deleting_its_node();
    let teardown = teardown(cx);
    teardown.update(cx, |teardown, cx| {
        teardown.seed(ending(), Walk::new(plan(standing(Counted::In))), cx);
        teardown.end(cx);
    });
    cx.run_until_parked();
    teardown.read_with(cx, |teardown, _| {
        assert_eq!(teardown.get().phase(), Phase::Running);
        let walk = teardown.get().walk().expect("a walk");
        assert_eq!(walk.insistable(), None);
        assert!(walk.only_here());
    });
}

#[gpui_kit::test]
fn a_node_goes_once_the_network_let_its_computer_go(cx: &mut TestAppContext) {
    let computer = computer_for_test(None, Vec::new());
    let teardown = teardown(cx);
    teardown.update(cx, |teardown, cx| {
        teardown.seed(ending(), Walk::new(plan(standing(Counted::In))), cx);
        teardown.end(cx);
    });
    cx.run_until_parked();
    assert_eq!(computer.removed(), vec![Step::Node(PathBuf::from(NODE))]);
    assert!(teardown.read_with(cx, |teardown, _| teardown.get().all_gone()));
}
