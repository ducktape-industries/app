use futures::executor::block_on;

use crate::fake::{Desk, NODE, standing, workspace_at};
use crate::{
    AccountKeys, Chain, Ending, OnChain, Plan, Seat, Untold, Why, ending_as_this_computer_tells,
};

fn ending() -> Chain {
    Chain {
        name: "ending".to_owned(),
        founded: 1,
        genesis: None,
    }
}

fn planned(chain: OnChain, runs_here: bool) -> Plan {
    Plan {
        chain,
        account: AccountKeys::Unneeded,
        node: runs_here.then(|| workspace_at(NODE)),
        places: Vec::new(),
        untold: Untold::default(),
    }
}

#[test]
fn a_plan_names_its_ending_by_the_node_this_computer_runs_and_the_members_beside_it() {
    assert_eq!(planned(OnChain::Elsewhere, false).ending(), Ending::Keys);
    let seated = |seat| planned(OnChain::Read(standing(seat)), true).ending();
    assert_eq!(seated(Seat::Alone), Ending::Node);
    assert_eq!(seated(Seat::Member), Ending::Member);
    assert_eq!(seated(Seat::Leaving), Ending::Member);
    assert_eq!(seated(Seat::None), Ending::Node);
    let unread = planned(OnChain::Unreadable(Why::Logged), true);
    assert_eq!(unread.ending(), Ending::Node);
}

#[test]
fn before_a_plan_this_computer_tells_a_node_it_runs_from_keys_alone() {
    let runs_it = Desk::running(&[(ending(), NODE)]);
    let told = block_on(ending_as_this_computer_tells(&runs_it, &ending()));
    assert_eq!(told, Ok(Ending::Node));
    let other = Chain {
        name: "ending".to_owned(),
        founded: 2,
        genesis: None,
    };
    let runs_another = Desk::running(&[(other, NODE)]);
    let told = block_on(ending_as_this_computer_tells(&runs_another, &ending()));
    assert_eq!(told, Ok(Ending::Keys));
}
