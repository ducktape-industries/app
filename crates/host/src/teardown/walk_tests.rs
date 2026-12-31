//! The order of a walk, what a node goes over, and that nothing keeps the person from deleting it here.

use std::path::{Path, PathBuf};

use futures::channel::mpsc;
use futures::executor::block_on;

use super::fake::{
    Desk, Fake, Heard, NODE, ending, link, reach, standing, unreached, workspace_at,
};
use super::{
    AccountKeys, Counted, Ended, Hears, Link, Next, OnChain, Over, Place, Plan, Risk, Standing,
    State, Step, Told, Unsaid, Untold, Walk, What, Why, run,
};

const UNSAID: &str = "/home/person/.ducktape/nodes/9c0d1e2f";

fn keys() -> What {
    What::Keys(PathBuf::from("/remotes/ending"))
}

fn halo() -> What {
    What::Halo(PathBuf::from("/halos/ending-1"))
}

fn plan(chain: OnChain) -> Plan {
    Plan {
        network: ending(),
        chain,
        account: AccountKeys::Unneeded,
        node: Some(workspace_at(NODE)),
        places: vec![place(keys())],
        untold: Untold::default(),
    }
}

fn place(what: What) -> Place {
    Place {
        what,
        present: true,
        bytes: 10,
    }
}

fn counted(counted: Counted) -> OnChain {
    OnChain::Read(standing(counted))
}

fn linked() -> OnChain {
    OnChain::Read(Standing {
        links: Ok(vec![link(4, "pond")]),
        ..standing(Counted::Last)
    })
}

fn with_people(links: Result<Vec<Link>, Why>) -> OnChain {
    OnChain::Read(Standing {
        links,
        hears: Ok(Some(Hears::People {
            named: vec!["Jun".to_owned()],
            more: 0,
        })),
        ..standing(Counted::Last)
    })
}

fn confirmed(plan: Plan) -> Walk {
    let mut walk = Walk::new(plan);
    assert_eq!(walk.next(), Next::Confirm);
    walk.confirm();
    walk
}

fn walked(walk: &mut Walk, desk: &Desk) {
    let (client, host, heard) = (unreached(), Fake::default(), Heard::default());
    let reach = reach(&client, &host, &heard);
    while let Next::Run(at) = walk.next() {
        let step = walk.started(at).expect("the step next names");
        let (tells, mut heard) = mpsc::unbounded();
        let ended = block_on(run(&step, walk, desk, Ok(&reach), tells));
        while let Ok(told) = heard.try_recv() {
            walk.told(at, told);
        }
        walk.took(at, ended);
    }
    assert!(host.sent().is_empty(), "{:?}", host.sent());
}

fn names(walk: &Walk) -> Vec<&'static str> {
    let name = |step: &Step| match step {
        Step::Links => "links",
        Step::Tell => "tell",
        Step::Leave => "leave",
        Step::Node(_) => "node",
        Step::Place(_) => "place",
    };
    walk.rows.iter().map(|row| name(&row.step)).collect()
}

fn waits_for(names: &[&str]) -> Told {
    Told::Waits(names.iter().map(|name| (*name).to_owned()).collect())
}

fn takes_off(node: &str, over: Over) -> String {
    format!("take off {node} over {over:?}")
}

fn removes(what: &What) -> String {
    format!("remove {what:?}")
}

#[test]
fn a_computer_beside_others_leaves_before_its_node_goes_and_its_keys_go_last() {
    let mut walk = confirmed(plan(counted(Counted::In)));
    assert_eq!(names(&walk), ["leave", "node", "place"]);
    let desk = Desk::default();
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Over);
    let done = vec![
        format!("leave by {NODE}"),
        takes_off(NODE, Over::Nothing),
        removes(&keys()),
    ];
    assert_eq!(desk.done(), done);
}

#[test]
fn a_node_goes_over_no_more_than_what_the_network_counted_it_as() {
    let goes = |chain: OnChain| {
        let mut walk = confirmed(plan(chain));
        assert_eq!(names(&walk), ["node", "place"]);
        let desk = Desk::default();
        walked(&mut walk, &desk);
        desk.done()[0].clone()
    };
    assert_eq!(goes(counted(Counted::Out)), takes_off(NODE, Over::Nothing));
    let awaited = goes(counted(Counted::Awaited));
    assert_eq!(awaited, takes_off(NODE, Over::Nothing));
    let last = goes(counted(Counted::Last));
    assert_eq!(last, takes_off(NODE, Over::ItsNetwork));
    let unstarted = goes(OnChain::Unstarted);
    assert_eq!(unstarted, takes_off(NODE, Over::Anything));
}

#[test]
fn a_halo_alone_is_taken_out_before_its_folder_goes() {
    let only_a_halo = Plan {
        node: None,
        places: vec![place(halo()), place(keys())],
        ..plan(counted(Counted::In))
    };
    let mut walk = confirmed(only_a_halo);
    let desk = Desk::default();
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Over);
    let done = vec![
        "leave by its halo".to_owned(),
        removes(&halo()),
        removes(&keys()),
    ];
    assert_eq!(desk.done(), done);
}

#[test]
fn a_refused_step_stops_the_walk_and_nothing_after_it_is_touched() {
    let stays_in = Desk {
        leave_refused: Some(Why::Logged),
        ..Desk::default()
    };
    let mut walk = confirmed(plan(counted(Counted::In)));
    walked(&mut walk, &stays_in);
    assert_eq!(walk.next(), Next::Refused);
    assert_eq!(walk.blocked_by(), Some(&Why::Logged));
    assert_eq!(stays_in.done(), vec![format!("leave by {NODE}")]);

    let stays_on = Desk {
        node_stays: vec![Over::Nothing],
        ..Desk::default()
    };
    let mut walk = confirmed(plan(counted(Counted::In)));
    walked(&mut walk, &stays_on);
    assert_eq!(walk.next(), Next::Refused);
    let done = vec![format!("leave by {NODE}"), takes_off(NODE, Over::Nothing)];
    assert_eq!(stays_on.done(), done);
    assert!(!walk.only_here(), "trying again asks the network first");
}

#[test]
fn links_go_first_and_the_person_goes_on_without_who_has_not_heard() {
    let mut walk = confirmed(plan(linked()));
    assert_eq!(names(&walk), ["links", "node", "place"]);
    assert_eq!(walk.started(1), None, "a step runs only in its turn");
    walk.started(0);
    walk.go_on();
    assert_eq!(walk.next(), Next::Wait, "gone on before it waited");
    walk.told(0, waits_for(&["pond"]));
    assert_eq!(walk.next(), Next::Wait);
    walk.go_on();
    assert_eq!(walk.rows[0].state, State::Ended(Ended::Unknown));
    let desk = Desk::default();
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Over);
    let done = vec![takes_off(NODE, Over::ItsNetwork), removes(&keys())];
    assert_eq!(desk.done(), done);
}

#[test]
fn everybody_is_told_after_the_links_and_before_the_node_goes() {
    let mut walk = confirmed(plan(with_people(Ok(vec![link(4, "pond")]))));
    assert_eq!(names(&walk), ["links", "tell", "node", "place"]);
    walk.started(0);
    walk.took(0, Ended::Done);
    walk.started(1);
    walk.told(1, waits_for(&[]));
    assert_eq!(walk.insistable(), Some(Risk::SomebodyUntold));
    assert!(!walk.is_taking_off(), "the node went before they heard it");
    walk.go_on();
    assert_eq!(walk.rows[1].state, State::Ended(Ended::Unknown));
    let desk = Desk::default();
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Over);
    let done = vec![takes_off(NODE, Over::ItsNetwork), removes(&keys())];
    assert_eq!(desk.done(), done);
}

#[test]
fn links_that_did_not_read_keep_nobody_from_being_told() {
    let mut walk = Walk::new(plan(with_people(Err(Why::Logged))));
    assert!(!walk.plan.leaves_all_untold());
    walk.confirm_undone(true);
    walk.confirm();
    assert_eq!(names(&walk), ["tell", "node", "place"]);
}

#[test]
fn a_node_that_waits_goes_over_anything_once_the_person_goes_on() {
    let mut walk = confirmed(plan(counted(Counted::Awaited)));
    walk.started(0);
    walk.told(0, waits_for(&[]));
    walk.go_on();
    let desk = Desk::default();
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Over);
    let done = vec![takes_off(NODE, Over::Anything), removes(&keys())];
    assert_eq!(desk.done(), done);
}

#[test]
fn what_a_step_told_after_it_ended_moves_nothing() {
    let mut walk = confirmed(plan(counted(Counted::Awaited)));
    walk.started(0);
    walk.took(0, Ended::Done);
    walk.told(0, waits_for(&[]));
    walk.told(0, Told::LetGo);
    assert_eq!(walk.rows[0].state, State::Ended(Ended::Done));
    assert!(!walk.only_here());
    assert_eq!(walk.next(), Next::Run(1));
}

#[test]
fn a_node_its_network_let_go_is_this_computers_alone_to_delete() {
    let mut walk = confirmed(plan(counted(Counted::Awaited)));
    walk.started(0);
    walk.told(0, waits_for(&[]));
    assert_eq!(walk.insistable(), Some(Risk::NetworkStops));
    walk.told(0, Told::LetGo);
    assert_eq!(walk.rows[0].state, State::Running);
    assert_eq!(walk.insistable(), None, "offered while it is deleted");
    walk.took(0, Ended::Refused(Why::NotAllowed));
    assert_eq!(walk.insistable(), Some(Risk::NodeStays));
    assert!(walk.only_here(), "its network has nothing more to say");
    walk.retry();
    let desk = Desk::default();
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Over);
    let done = vec![takes_off(NODE, Over::Anything), removes(&keys())];
    assert_eq!(desk.done(), done);
}

#[test]
fn links_passed_leave_the_node_to_what_its_network_counts_it_as_now() {
    let desk = Desk {
        node_stays: vec![Over::ItsNetwork],
        ..Desk::default()
    };
    let mut walk = confirmed(plan(linked()));
    walk.started(0);
    walk.took(0, Ended::Refused(Why::Logged));
    assert_eq!(walk.insistable(), Some(Risk::LinksStay));
    walk.insist();
    assert_eq!(walk.rows[0].state, State::Ended(Ended::Skipped));
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Refused);
    assert_eq!(desk.done(), vec![takes_off(NODE, Over::ItsNetwork)]);
    assert!(!walk.only_here(), "trying again asks the network first");
    assert_eq!(walk.insistable(), Some(Risk::NetworkStops));
    walk.insist();
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Over);
    let then = vec![takes_off(NODE, Over::Anything), removes(&keys())];
    assert_eq!(desk.done()[1..], then);
}

#[test]
fn an_unread_part_waits_for_the_person_to_say_it_stays_undone() {
    let unread = Standing {
        links: Err(Why::Logged),
        ..standing(Counted::Last)
    };
    for chain in [OnChain::Unreadable(Why::Logged), OnChain::Read(unread)] {
        let mut walk = confirmed(plan(chain));
        assert_eq!(walk.next(), Next::Confirm);
        walk.confirm_undone(true);
        walk.confirm();
        assert_eq!(walk.next(), Next::Run(0));
    }
}

#[test]
fn a_place_that_stays_keeps_no_other_and_runs_again_alone() {
    let desk = Desk {
        stays: Some(halo()),
        ..Desk::default()
    };
    let mut walk = confirmed(Plan {
        places: vec![place(halo()), place(keys())],
        ..plan(OnChain::Unstarted)
    });
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Refused);
    assert!(!walk.blocked());
    assert_eq!(walk.insistable(), None, "only this computer refuses it");
    let tried = vec![
        takes_off(NODE, Over::Anything),
        removes(&halo()),
        removes(&keys()),
    ];
    assert_eq!(desk.done(), tried);
    assert!(walk.only_here());
    walk.retry();
    assert_eq!(walk.next(), Next::Run(1));
    walk.started(1);
    walk.took(1, Ended::Done);
    assert_eq!(walk.next(), Next::Over);
}

#[test]
fn no_step_keeps_the_node_from_the_person_whatever_it_answers_or_never_does() {
    let chains = [
        linked(),
        with_people(Ok(Vec::new())),
        counted(Counted::In),
        counted(Counted::Awaited),
        counted(Counted::Out),
        counted(Counted::Last),
    ];
    let stands = [
        State::Running,
        State::Waits(vec!["pond".to_owned()]),
        State::Ended(Ended::Refused(Why::Logged)),
        State::Ended(Ended::Refused(Why::InDoubt)),
    ];
    for chain in chains {
        let rows = Walk::new(plan(chain.clone())).rows;
        let ahead = rows
            .iter()
            .filter(|row| !matches!(row.step, Step::Place(_)));
        let held = (0..ahead.count()).flat_map(|at| stands.iter().map(move |stands| (at, stands)));
        for (at, stands) in held {
            let mut walk = confirmed(plan(chain.clone()));
            for before in 0..at {
                walk.started(before);
                walk.took(before, Ended::Done);
            }
            let step = walk.started(at).expect("the step next names");
            match stands {
                State::Waits(names) => walk.told(at, Told::Waits(names.clone())),
                State::Ended(ended) => walk.took(at, ended.clone()),
                State::Due | State::Running => {}
            }
            assert!(
                !walk.only_here(),
                "trying {step:?} again reads the network first"
            );
            walk.insist();
            let desk = Desk::default();
            walked(&mut walk, &desk);
            assert_eq!(walk.next(), Next::Over, "{step:?} {stands:?}");
            let over = match step {
                Step::Links | Step::Tell => Over::ItsNetwork,
                _ => Over::Anything,
            };
            let gone = vec![takes_off(NODE, over), removes(&keys())];
            assert_eq!(desk.done(), gone, "{step:?} {stands:?}");
        }
    }
}

#[test]
fn a_node_that_will_not_go_even_so_is_passed_by_a_second_press() {
    let desk = Desk {
        node_stays: vec![Over::Nothing, Over::Anything],
        ..Desk::default()
    };
    let mut walk = confirmed(plan(counted(Counted::In)));
    walk.started(0);
    assert_eq!(walk.insistable(), Some(Risk::NetworkStops));
    walk.insist();
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Refused);
    assert_eq!(desk.done(), vec![takes_off(NODE, Over::Anything)]);
    assert_eq!(walk.insistable(), Some(Risk::NodeStays));
    walk.insist();
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Over);
    let ended = |at: usize| walk.rows[at].state.clone();
    assert_eq!(ended(0), State::Ended(Ended::Unknown));
    assert_eq!(ended(1), State::Ended(Ended::Skipped));
    assert_eq!(ended(2), State::Ended(Ended::Done));
}

#[test]
fn deleting_it_anyway_names_what_it_leaves_behind() {
    let risk = |plan: Plan| {
        let mut walk = Walk::new(plan);
        assert_eq!(walk.insistable(), None, "before the confirm");
        walk.confirm();
        walk.started(0);
        walk.insistable()
    };
    assert_eq!(risk(plan(linked())), Some(Risk::LinksStay));
    let leaves = plan(counted(Counted::In));
    assert_eq!(risk(leaves.clone()), Some(Risk::NetworkStops));
    let only_a_halo = Plan {
        node: None,
        places: vec![place(halo())],
        ..leaves
    };
    assert_eq!(risk(only_a_halo), Some(Risk::StaysListed));
    let awaited = plan(counted(Counted::Awaited));
    assert_eq!(risk(awaited), Some(Risk::NetworkStops));
    let unstarted = risk(plan(OnChain::Unstarted));
    assert_eq!(unstarted, None, "it goes over anything as it is");
}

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
fn a_workspace_that_says_no_network_goes_only_where_the_person_says_so() {
    let path = Path::new(UNSAID);
    let mut walk = beside_a_workspace_that_says_no_network();
    assert_eq!(names(&walk), ["place"]);
    assert!(!walk.takes_untold());
    walk.take(path, true);
    assert!(walk.takes(path));
    assert_eq!(names(&walk), ["node", "place"]);
    walk.take(path, false);
    assert_eq!(names(&walk), ["place"]);
    walk.take(path, true);
    walk.confirm();
    walk.take(path, false);
    assert!(walk.takes_untold(), "taken back after the confirm");
    let desk = Desk::default();
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Over);
    let done = vec![takes_off(UNSAID, Over::Anything), removes(&keys())];
    assert_eq!(desk.done(), done);
}

#[test]
fn a_workspace_that_says_no_network_and_will_not_go_is_passed_by_a_press() {
    let mut walk = beside_a_workspace_that_says_no_network();
    walk.take(Path::new(UNSAID), true);
    walk.confirm();
    let desk = Desk {
        node_stays: vec![Over::Anything],
        ..Desk::default()
    };
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Refused);
    assert_eq!(walk.insistable(), Some(Risk::NodeStays));
    walk.insist();
    walked(&mut walk, &desk);
    assert_eq!(walk.next(), Next::Over);
}
