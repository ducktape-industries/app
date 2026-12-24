//! The order of a walk, and that nothing is stopped or deleted while the network counts on the node.

use std::path::{Path, PathBuf};

use ducktape_locale::Phrase;
use futures::executor::block_on;
use serde_json::{Value, json};

use crate::fake::{Desk, Fake, NODE, Told, reach, standing, unreached, workspace_at};
use crate::{
    AccountKeys, Ended, Held, Link, Model, Next, OnChain, Place, Plan, Seat, Standing, State, Step,
    Unsaid, Untold, Walk, What, Why, Workspace, run, unfounded,
};

fn keys() -> What {
    What::Keys(PathBuf::from("/remotes/ending"))
}

fn plan(chain: OnChain) -> Plan {
    Plan {
        chain,
        account: AccountKeys::Unneeded,
        node: Some(workspace_at(NODE)),
        places: vec![Place {
            what: keys(),
            present: true,
            bytes: 10,
        }],
        untold: Untold::default(),
    }
}

fn with_a_model(seat: Seat) -> Standing {
    let model = Model {
        provider: "anthropic".to_owned(),
        name: "mine".to_owned(),
    };
    Standing {
        models: Ok(vec![model]),
        ..standing(seat)
    }
}

fn confirmed(chain: OnChain) -> Walk {
    let mut walk = Walk::new(plan(chain));
    assert_eq!(walk.next(), Next::Confirm);
    walk.confirm();
    walk
}

fn walked(walk: &mut Walk, desk: &Desk, host: &Fake, told: &Told) {
    let client = unreached();
    let reach = reach(&client, host, told);
    while let Next::Run(at) = walk.next() {
        let step = walk.started(at).expect("the step next names");
        let state = block_on(run(&step, walk, desk, Ok(&reach)));
        walk.took(at, state);
    }
}

fn names(walk: &Walk) -> Vec<&'static str> {
    let name = |step: &Step| match step {
        Step::Link(_) => "link",
        Step::Leave => "leave",
        Step::Model(_) => "model",
        Step::HandOver => "hand over",
        Step::Stop(_) => "stop",
        Step::Place(_) => "place",
    };
    walk.rows.iter().map(|row| name(&row.step)).collect()
}

fn validated_by_others(membership: Value) -> Fake {
    Fake::answering(&[
        ("valset validators", json!({"validators": ["ef01"]})),
        ("valset membership", json!({"membership": membership})),
    ])
}

fn left() -> Fake {
    validated_by_others(Value::Null)
}

fn closes() -> Told {
    Told::seating(&[&["abcd", "ef01"], &["ef01"]])
}

#[test]
fn a_member_beside_others_leaves_and_hands_over_before_its_node_stops_and_goes() {
    let mut walk = confirmed(OnChain::Read(with_a_model(Seat::Member)));
    let order = ["model", "leave", "hand over", "stop", "place", "place"];
    assert_eq!(names(&walk), order);
    let desk = Desk::default();
    walked(&mut walk, &desk, &left(), &closes());
    assert_eq!(walk.next(), Next::Over);
    assert_eq!(
        desk.done(),
        vec![
            format!("leave {NODE}"),
            format!("stop {NODE}"),
            format!("remove {:?}", What::Workspace(PathBuf::from(NODE))),
            format!("remove {:?}", keys()),
        ]
    );
}

#[test]
fn a_refused_step_stops_the_walk_and_nothing_after_it_is_touched() {
    let refused = || Some(Phrase::as_is("refused"));
    let desk = Desk::default();
    let mut walk = confirmed(OnChain::Read(with_a_model(Seat::Member)));
    let unremoved = left().refusing("ducktape-industries/model remove", "unauthorized");
    walked(&mut walk, &desk, &unremoved, &closes());
    assert_eq!(walk.next(), Next::Refused);
    assert!(desk.done().is_empty(), "left with its model account behind");

    let leave = Desk {
        leave_refused: refused(),
        ..Desk::default()
    };
    let mut walk = confirmed(OnChain::Read(with_a_model(Seat::Member)));
    walked(&mut walk, &leave, &left(), &closes());
    assert_eq!(walk.next(), Next::Refused);
    assert_eq!(leave.done(), vec![format!("leave {NODE}")]);

    let stop = Desk {
        stop_refused: refused(),
        ..Desk::default()
    };
    let mut walk = confirmed(OnChain::Read(with_a_model(Seat::Member)));
    walked(&mut walk, &stop, &left(), &closes());
    assert_eq!(walk.next(), Next::Refused);
    let done = vec![format!("leave {NODE}"), format!("stop {NODE}")];
    assert_eq!(stop.done(), done);
    assert!(!walk.stopped());
}

#[test]
fn a_network_that_does_not_go_on_without_the_node_keeps_it_running() {
    let desk = Desk::default();
    let mut walk = confirmed(OnChain::Read(with_a_model(Seat::Member)));
    let halted = Told::seating(&[&["abcd", "ef01"], &["abcd", "ef01"]]);
    walked(&mut walk, &desk, &left(), &halted);
    assert_eq!(walk.next(), Next::Refused);
    assert_eq!(desk.done(), vec![format!("leave {NODE}")]);
}

#[test]
fn a_running_step_is_passed_without_knowing_only_where_no_block_may_tell_it() {
    let mut member = confirmed(OnChain::Read(with_a_model(Seat::Member)));
    member.pass_unknown();
    assert_eq!(member.next(), Next::Run(0));
    for at in 0..2 {
        member.started(at);
        member.pass_unknown();
        assert_eq!(member.rows[at].state, State::Running);
        member.took(at, State::Ended(Ended::Done));
    }
    member.started(2);
    member.pass_unknown();
    assert_eq!(member.rows[2].state, State::Ended(Ended::Unknown));
    assert_eq!(member.next(), Next::Run(3));

    let mut leaving = confirmed(OnChain::Read(with_a_model(Seat::Leaving)));
    let order = ["model", "hand over", "stop", "place", "place"];
    assert_eq!(names(&leaving), order);
    leaving.started(0);
    leaving.pass_unknown();
    assert_eq!(leaving.next(), Next::Run(1));
}

#[test]
fn a_node_the_network_counts_on_since_the_plan_does_not_stop() {
    let both = json!({"validators": ["abcd", "ef01"]});
    let joined = Fake::answering(&[
        ("valset validators", both),
        ("valset membership", json!({"membership": {"key": "abcd"}})),
    ]);
    let desk = Desk::default();
    let mut alone = confirmed(OnChain::Read(with_a_model(Seat::Alone)));
    assert_eq!(names(&alone), ["model", "stop", "place", "place"]);
    walked(&mut alone, &desk, &joined, &Told::default());
    assert_eq!(alone.next(), Next::Refused);
    let leaves_first = State::Ended(Ended::Refused(Why::LeavesFirst));
    assert_eq!(alone.rows[1].state, leaves_first);

    let mut unseated = confirmed(OnChain::Read(standing(Seat::None)));
    walked(&mut unseated, &desk, &left(), &closes());
    assert_eq!(unseated.next(), Next::Refused);
    let still_counted = State::Ended(Ended::Refused(Why::StillCounted));
    assert_eq!(unseated.rows[0].state, still_counted);
    assert!(desk.done().is_empty());
}

#[test]
fn a_held_link_lets_the_other_links_run_and_nothing_after_them() {
    let link = |id| Link {
        id,
        name: "other".to_owned(),
        confirmed: true,
    };
    let linked = Standing {
        links: Ok(vec![link(4), link(5)]),
        ..with_a_model(Seat::Alone)
    };
    let mut walk = confirmed(OnChain::Read(linked));
    assert_eq!(walk.next(), Next::Run(0));
    assert_eq!(walk.started(1), None, "a step runs only in its turn");
    walk.started(0);
    assert_eq!(walk.next(), Next::Wait);
    walk.took(0, State::Held(Held::Asked("teardown-5-4".to_owned())));
    assert_eq!(walk.next(), Next::Run(1));
    walk.started(1);
    walk.took(1, State::Held(Held::Unasked(Why::Logged)));
    assert_eq!(walk.next(), Next::Wait);
    assert_eq!(walk.asked(), vec![(4, "teardown-5-4".to_owned())]);
    walk.link_ended(4, Ended::Done);
    assert_eq!(walk.next(), Next::Wait);
    walk.link_ended(5, Ended::Done);
    assert_eq!(walk.next(), Next::Run(2));
}

#[test]
fn an_unread_part_waits_for_the_person_to_say_it_stays_undone() {
    let unread = Standing {
        links: Err(Why::Logged),
        ..standing(Seat::Alone)
    };
    for chain in [OnChain::Unreadable(Why::Logged), OnChain::Read(unread)] {
        let mut walk = confirmed(chain);
        assert_eq!(walk.next(), Next::Confirm);
        walk.confirm_undone(true);
        walk.confirm();
        assert_eq!(walk.next(), Next::Run(0));
    }
}

#[test]
fn a_node_no_founder_key_was_made_for_goes_even_where_it_does_not_stop() {
    let workspace = || Some(PathBuf::from(NODE));
    let place = What::Workspace(PathBuf::from(NODE));
    let done = vec![format!("stop {NODE}"), format!("remove {place:?}")];
    let running = Desk {
        stop_refused: Some(Phrase::as_is("still running")),
        ..Desk::default()
    };
    for desk in [Desk::default(), running] {
        assert_eq!(block_on(unfounded(&desk, workspace())), Ok(()));
        assert_eq!(desk.done(), done);
    }
    let kept = Desk {
        stays: Some(place),
        ..Desk::default()
    };
    let refused = block_on(unfounded(&kept, workspace()));
    assert_eq!(refused, Err(Why::NotAllowed));
}

#[test]
fn a_node_in_its_persons_own_folder_is_stopped_and_let_go_and_the_folder_stays() {
    let folder = PathBuf::from("/home/person/.ducktape");
    let node = Workspace {
        path: folder.clone(),
        bytes: 0,
        stays: true,
    };
    let mut walk = Walk::new(Plan {
        node: Some(node),
        ..plan(OnChain::Unstarted)
    });
    walk.confirm();
    let desk = Desk::default();
    walked(&mut walk, &desk, &Fake::default(), &Told::default());
    assert_eq!(walk.next(), Next::Over);
    let done = [
        format!("stop {}", folder.display()),
        format!("remove {:?}", What::LetGo(folder)),
        format!("remove {:?}", keys()),
    ];
    assert_eq!(desk.done(), done);
}

#[test]
fn a_place_that_stays_keeps_no_other_and_runs_again_alone() {
    let workspace = What::Workspace(PathBuf::from(NODE));
    let desk = Desk {
        stays: Some(workspace.clone()),
        ..Desk::default()
    };
    let mut walk = confirmed(OnChain::Unstarted);
    walked(&mut walk, &desk, &Fake::default(), &Told::default());
    assert_eq!(walk.next(), Next::Refused);
    assert!(!walk.blocked());
    assert!(!walk.insistable(), "only this computer refuses it");
    let tried = [
        format!("stop {NODE}"),
        format!("remove {workspace:?}"),
        format!("remove {:?}", keys()),
    ];
    assert_eq!(desk.done(), tried);
    assert!(walk.only_here());
    walk.retry();
    assert_eq!(walk.next(), Next::Run(1));
    walk.started(1);
    walk.took(1, State::Ended(Ended::Done));
    assert_eq!(walk.next(), Next::Over);
}

#[test]
fn no_step_keeps_the_node_from_the_person_whatever_it_answers_or_never_does() {
    let link = Link {
        id: 4,
        name: "other".to_owned(),
        confirmed: true,
    };
    let linked = Standing {
        links: Ok(vec![link]),
        ..with_a_model(Seat::Alone)
    };
    let chains = [
        OnChain::Read(linked),
        OnChain::Read(with_a_model(Seat::Member)),
        OnChain::Read(with_a_model(Seat::Leaving)),
        OnChain::Read(with_a_model(Seat::None)),
        OnChain::Unreadable(Why::Logged),
        OnChain::Unstarted,
    ];
    let stands = [
        State::Running,
        State::Held(Held::Unasked(Why::Logged)),
        State::Ended(Ended::Refused(Why::Logged)),
        State::Ended(Ended::Refused(Why::InDoubt)),
    ];
    let gone = [
        format!("remove {:?}", What::Workspace(PathBuf::from(NODE))),
        format!("remove {:?}", keys()),
    ];
    for chain in chains {
        let ahead = Walk::new(plan(chain.clone())).rows;
        let ahead = ahead
            .iter()
            .filter(|row| !matches!(row.step, Step::Place(_)));
        let steps = ahead.count();
        let held = (0..steps).flat_map(|at| stands.iter().map(move |stands| (at, stands)));
        for (at, stands) in held {
            let mut walk = Walk::new(plan(chain.clone()));
            walk.confirm_undone(true);
            walk.confirm();
            for before in 0..at {
                walk.started(before);
                walk.took(before, State::Ended(Ended::Done));
            }
            let step = walk.started(at).expect("the step next names");
            walk.took(at, stands.clone());
            assert!(
                !walk.only_here(),
                "trying {step:?} again reads the network first"
            );
            walk.insist();
            let (silent, desk) = (Fake::default(), Desk::default());
            walked(&mut walk, &desk, &silent, &Told::default());
            assert_eq!(walk.next(), Next::Over, "{step:?} {stands:?}");
            let mut done = desk.done();
            done.retain(|done| !done.starts_with("stop"));
            assert_eq!(done, gone, "{step:?} {stands:?}");
            assert!(silent.sent().is_empty(), "{step:?} {stands:?}");
        }
    }
}

#[test]
fn a_node_that_does_not_stop_either_is_passed_by_a_second_press() {
    let desk = Desk {
        stop_refused: Some(Phrase::as_is("still running")),
        ..Desk::default()
    };
    let silent = Fake::default();
    let mut walk = confirmed(OnChain::Read(with_a_model(Seat::Member)));
    walk.started(0);
    assert!(!walk.let_go());
    walk.insist();
    walked(&mut walk, &desk, &silent, &Told::default());
    assert_eq!(walk.next(), Next::Refused);
    assert_eq!(desk.done(), vec![format!("stop {NODE}")]);
    assert!(walk.let_go());
    walk.insist();
    walked(&mut walk, &desk, &silent, &Told::default());
    assert_eq!(walk.next(), Next::Over);
    let ended = |at: usize| walk.rows[at].state.clone();
    assert_eq!(ended(0), State::Ended(Ended::Unknown));
    for skipped in 1..4 {
        assert_eq!(ended(skipped), State::Ended(Ended::Skipped));
    }
}

#[test]
fn deleting_it_anyway_is_offered_only_while_a_step_waits_or_after_one_was_refused() {
    let mut walk = Walk::new(plan(OnChain::Unstarted));
    assert!(!walk.insistable(), "before the confirm");
    walk.insist();
    walk.confirm();
    walk.started(0);
    assert!(walk.insistable(), "while the node stops");
    walk.took(0, State::Ended(Ended::Done));
    walk.started(1);
    assert!(!walk.insistable(), "while a place is deleted");
    walk.took(1, State::Ended(Ended::Done));
    walk.started(2);
    walk.took(2, State::Ended(Ended::Done));
    assert_eq!(walk.next(), Next::Over);
    assert!(!walk.insistable(), "once it is over");
}

const UNSAID: &str = "/home/person/.ducktape/nodes/9c0d1e2f";

fn beside_a_workspace_that_says_no_network() -> Walk {
    let unsaid = Unsaid {
        workspace: workspace_at(UNSAID),
        why: Why::Logged,
    };
    Walk::new(Plan {
        node: None,
        untold: Untold {
            workspaces: vec![unsaid],
            places: Vec::new(),
        },
        ..plan(OnChain::Elsewhere)
    })
}

#[test]
fn a_workspace_that_says_no_network_may_be_the_one_the_network_counts_on() {
    let mut walk = beside_a_workspace_that_says_no_network();
    assert!(walk.let_go(), "no node goes");
    walk.take(Path::new(UNSAID), true);
    assert!(!walk.let_go(), "the network was never asked about it");
    walk.confirm();
    let desk = Desk {
        stop_refused: Some(Phrase::as_is("still running")),
        ..Desk::default()
    };
    walked(&mut walk, &desk, &Fake::default(), &Told::default());
    assert_eq!(walk.next(), Next::Refused);
    assert!(!walk.let_go(), "it was not asked by a refused stop either");
    walk.insist();
    walked(&mut walk, &desk, &Fake::default(), &Told::default());
    assert_eq!(walk.next(), Next::Over);
}

#[test]
fn a_workspace_that_says_no_network_goes_only_where_the_person_says_so() {
    let path = PathBuf::from(UNSAID);
    let mut walk = beside_a_workspace_that_says_no_network();
    assert_eq!(names(&walk), ["place"]);
    walk.take(&path, true);
    assert!(walk.takes(&path));
    assert_eq!(names(&walk), ["stop", "place", "place"]);
    walk.take(&path, false);
    assert_eq!(names(&walk), ["place"]);
    walk.take(&path, true);
    walk.confirm();
    let desk = Desk::default();
    walked(&mut walk, &desk, &Fake::default(), &Told::default());
    assert_eq!(walk.next(), Next::Over);
    let stopped = format!("stop {}", path.display());
    assert_eq!(desk.done()[0], stopped);
}
