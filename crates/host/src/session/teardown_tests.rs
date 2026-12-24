use std::path::PathBuf;

use ducktape_teardown::{
    AccountKeys, Chain, Ended, Ending, Held, Link, Next, OnChain, Plan, Reached, Seat, Standing,
    State, Untold, Walk, What, Workspace,
};
use gpui_kit::{AppContext as _, Entity, TestAppContext};

use super::{Here, Phase, Teardown, TeardownState};
use crate::contract::testing::{
    computer_beside_a_silent_network, computer_for_test, computer_that_does_not_stop,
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

fn standing(seat: Seat) -> OnChain {
    let links = match seat {
        Seat::Alone => vec![Link {
            id: 4,
            name: "pond-house".to_owned(),
            confirmed: true,
        }],
        _ => Vec::new(),
    };
    OnChain::Read(Standing {
        reached: Reached {
            valset: "valset".to_owned(),
            crosspond: Some("crosspond".to_owned()),
            identity: "identity".to_owned(),
            me: Some(5),
        },
        node_key: vec![1],
        seat,
        links: Ok(links),
        models: Ok(Vec::new()),
    })
}

fn planned(chain: OnChain) -> TeardownState {
    TeardownState {
        ends: Some(ending()),
        walk: Some(Ok(Walk::new(plan(chain)))),
        here: None,
    }
}

fn walked(state: &mut TeardownState, ended: State) {
    state.walked(|walk| {
        let Next::Run(at) = walk.next() else {
            panic!("no step is next: {walk:?}");
        };
        walk.started(at);
        walk.took(at, ended);
    });
}

#[test]
fn the_phase_is_read_off_the_walk() {
    let mut state = TeardownState::default();
    assert_eq!(state.phase(), Phase::Closed);
    state.ends = Some(ending());
    assert_eq!(state.phase(), Phase::Reading);
    state = planned(standing(Seat::Alone));
    assert_eq!(state.phase(), Phase::Confirming);
    state.walked(Walk::confirm);
    walked(
        &mut state,
        State::Held(Held::Asked("teardown-5-4".to_owned())),
    );
    assert_eq!(state.phase(), Phase::Waiting);

    state = planned(standing(Seat::Member));
    state.walked(Walk::confirm);
    let start = |state: &mut TeardownState, at| {
        state.walked(|walk| {
            walk.started(at);
        })
    };
    start(&mut state, 0);
    assert_eq!(state.phase(), Phase::Asking);
    state.walked(|walk| walk.took(0, State::Ended(Ended::Done)));
    start(&mut state, 1);
    assert_eq!(state.phase(), Phase::HandingOver);
    state.walked(|walk| walk.took(1, State::Ended(Ended::Done)));
    start(&mut state, 2);
    assert_eq!(state.phase(), Phase::Running);
    state.walked(|walk| walk.took(2, State::Ended(Ended::Refused("silent".into()))));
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
    state.walk = planned(standing(Seat::Member)).walk;
    assert_eq!(state.ending(), Ending::Member, "the plan tells it apart");
}

fn teardown(cx: &mut TestAppContext) -> Entity<Teardown> {
    let session = cx.update(super::super::tests::session);
    let (chain, account, _) = session.read_with(cx, |session, _| session.parts());
    cx.new(|cx| Teardown::new(chain, account, &session, cx))
}

#[gpui_kit::test]
fn a_node_that_did_not_stop_keeps_its_workspace(cx: &mut TestAppContext) {
    let computer = computer_that_does_not_stop("still running");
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
        assert!(!walk.stopped());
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
        teardown.seed(ending(), Walk::new(plan(standing(Seat::Member))), cx);
        teardown.end(cx);
    });
    cx.run_until_parked();
    let phase = teardown.read_with(cx, |teardown, _| teardown.get().phase());
    assert_eq!(phase, Phase::Asking);
    assert!(computer.removed().is_empty(), "deleted before the press");
    assert!(deleted_here(&teardown, cx));
    let gone = vec![What::Workspace(PathBuf::from(NODE))];
    assert_eq!(computer.removed(), gone);
}

#[gpui_kit::test]
fn a_node_that_does_not_stop_goes_once_the_person_says_so(cx: &mut TestAppContext) {
    let computer = computer_that_does_not_stop("still running");
    let teardown = teardown(cx);
    teardown.update(cx, |teardown, cx| {
        teardown.seed(ending(), Walk::new(plan(OnChain::Unstarted)), cx);
        teardown.delete_here(cx);
        teardown.end(cx);
    });
    cx.run_until_parked();
    assert!(computer.removed().is_empty(), "deleted before the press");
    assert!(deleted_here(&teardown, cx));
    let gone = vec![What::Workspace(PathBuf::from(NODE))];
    assert_eq!(computer.removed(), gone);
}

#[gpui_kit::test]
fn a_node_that_stopped_goes_with_its_workspace(cx: &mut TestAppContext) {
    let computer = computer_for_test(None, Vec::new());
    let teardown = teardown(cx);
    teardown.update(cx, |teardown, cx| {
        teardown.seed(ending(), Walk::new(plan(OnChain::Unstarted)), cx);
        teardown.end(cx);
    });
    cx.run_until_parked();
    assert_eq!(
        computer.removed(),
        vec![What::Workspace(PathBuf::from(NODE))]
    );
    assert!(teardown.read_with(cx, |teardown, _| teardown.get().all_gone()));
}
