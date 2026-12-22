use futures::executor::block_on;

use crate::fake::{Desk, NODE, workspace_at};
use crate::{Chain, Ending, OnChain, Plan, Reached, Standing, ending_as_this_computer_tells};

fn ending() -> Chain {
    Chain {
        name: "ending".to_owned(),
        founded: 1,
        genesis: None,
    }
}

fn standing(validators: usize, validating: bool) -> Standing {
    Standing {
        reached: Reached {
            valset: "valset".to_owned(),
            crosspond: None,
            node_key: vec![1],
        },
        validators,
        validating,
        links: Vec::new(),
        models: Vec::new(),
    }
}

fn planned(chain: OnChain, runs_here: bool) -> Plan {
    Plan {
        ends: ending(),
        chain,
        node: runs_here.then(|| workspace_at(NODE)),
        places: Vec::new(),
    }
}

#[test]
fn a_plan_names_its_ending_by_the_node_this_computer_runs_and_the_validators_beside_it() {
    assert_eq!(planned(OnChain::Elsewhere, false).ending(), Ending::Keys);
    let alone = planned(OnChain::Read(standing(1, true)), true);
    assert_eq!(alone.ending(), Ending::Node);
    let beside_others = planned(OnChain::Read(standing(3, true)), true);
    assert_eq!(beside_others.ending(), Ending::Validator);
    let not_validating = planned(OnChain::Read(standing(3, false)), true);
    assert_eq!(not_validating.ending(), Ending::Node);
    let unread = planned(OnChain::Unreadable("no answer".to_owned()), true);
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
