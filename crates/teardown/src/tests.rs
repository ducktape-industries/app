use std::path::PathBuf;

use futures::executor::block_on;
use serde_json::json;

use crate::fake::{Desk, Fake, NODE, node, unreached, workspace_at};
use crate::{
    Chain, Consent, Delivery, Ended, Link, Model, OnChain, Place, Plan, Reached, What, ask_peer,
    chain, close_link, close_when_delivered, deleted_in_order, delivery, leave, plan, remove_local,
    remove_model, stop_node,
};

const ME: u64 = 5;
const NODE_KEY: [u8; 2] = [0xab, 0xcd];

fn ending() -> Chain {
    Chain {
        name: "ending".to_owned(),
        founded: 1_796_000_000_000,
    }
}

fn reached() -> Reached {
    Reached {
        valset: "valset".to_owned(),
        crosspond: Some("crosspond".to_owned()),
        node_key: NODE_KEY.to_vec(),
    }
}

fn link(id: u64) -> Link {
    Link {
        id,
        name: "other".to_owned(),
        confirmed: true,
    }
}

fn open_link() -> serde_json::Value {
    json!({"link": {"closed": false, "name": "other", "peer": 9}})
}

fn closed_link() -> serde_json::Value {
    json!({"link": {"closed": true, "name": "other", "peer": 9}})
}

#[test]
fn a_network_whose_node_runs_on_another_computer_leaves_the_chain_alone() {
    let other = Chain {
        name: "ending".to_owned(),
        founded: 1,
    };
    let desk = Desk::running(&[(other, NODE)]);
    let planned = block_on(plan(&desk, None, ME, ending(), None)).expect("a plan");
    assert_eq!(planned.chain, OnChain::Elsewhere);
    assert_eq!(planned.node, None);
}

#[test]
fn of_two_nodes_here_only_the_one_whose_workspace_names_the_chain_is_stopped_and_deleted() {
    let other = Chain {
        name: "other".to_owned(),
        founded: 2,
    };
    let beside = "/home/person/.ducktape/nodes/5e6f7a8b";
    let desk = Desk::running(&[(other, beside), (ending(), NODE)]);
    let planned = block_on(plan(&desk, None, ME, ending(), None)).expect("a plan");
    assert_eq!(planned.node, Some(workspace_at(NODE)));
    assert_eq!(block_on(stop_node(&desk, &planned)), Ended::Done);
    assert_eq!(desk.done(), vec![format!("stop {NODE}")]);
    let deleted = deleted_in_order(&planned);
    assert_eq!(deleted, vec![What::Workspace(PathBuf::from(NODE))]);
}

#[test]
fn a_node_that_does_not_answer_leaves_the_chain_unreadable() {
    let desk = Desk::running(&[(ending(), NODE)]);
    let planned = block_on(plan(&desk, None, ME, ending(), None)).expect("a plan");
    assert!(matches!(planned.chain, OnChain::Unreadable(_)));
    assert!(planned.node.is_some());
}

#[test]
fn the_one_validator_ends_the_network_with_its_open_links_and_the_models_it_added() {
    let host = Fake::answering(&[
        ("valset validators", json!({"validators": ["abcd"]})),
        (
            "crosspond relays",
            json!({"relays": {"relays": [[1, []], [2, []]], "next": null}}),
        ),
        ("crosspond ports", json!({"ports": [["chat", [2, 3]]]})),
        ("crosspond link", open_link()),
        (
            "model accounts",
            json!({"accounts": {"items": [
            {"account": {"provider": "anthropic", "name": "mine", "owner": ME, "node": "ff"}},
            {"account": {"provider": "anthropic", "name": "theirs", "owner": 6, "node": "ff"}},
        ], "next": null}}),
        ),
    ]);
    let client = unreached();
    let standing = block_on(chain::standing(&node(&client, &host), reached(), ME)).expect("read");
    assert!(standing.ends_network());
    assert!(!standing.leaves());
    let ids: Vec<u64> = standing.links.iter().map(|link| link.id).collect();
    assert_eq!(ids, vec![1, 2, 3]);
    let mine = Model {
        provider: "anthropic".to_owned(),
        name: "mine".to_owned(),
    };
    assert_eq!(standing.models, vec![mine]);
}

#[test]
fn a_validator_beside_others_leaves_and_a_refused_leave_says_why() {
    let host = Fake::answering(&[
        ("valset validators", json!({"validators": ["abcd", "ef01"]})),
        (
            "crosspond relays",
            json!({"relays": {"relays": [], "next": null}}),
        ),
        ("crosspond ports", json!({"ports": []})),
        (
            "model accounts",
            json!({"accounts": {"items": [], "next": null}}),
        ),
    ]);
    let client = unreached();
    let standing = block_on(chain::standing(&node(&client, &host), reached(), ME)).expect("read");
    assert!(standing.leaves());
    let planned = Plan {
        ends: ending(),
        chain: OnChain::Read(standing),
        node: Some(workspace_at(NODE)),
        places: Vec::new(),
    };
    let desk = Desk {
        leave_refused: Some("the last validator cannot leave".to_owned()),
        ..Desk::default()
    };
    let left = block_on(leave(&desk, &planned));
    assert_eq!(
        left,
        Ended::Refused("the last validator cannot leave".to_owned())
    );
    assert_eq!(desk.done(), vec![format!("leave {NODE}")]);
}

#[test]
fn a_network_without_crosspond_or_model_has_no_links_or_models_and_its_validator_still_leaves() {
    let host = Fake::answering(&[("valset validators", json!({"validators": ["abcd", "ef01"]}))])
        .refusing("model accounts", abi::reason::UNKNOWN_PROGRAM);
    let client = unreached();
    let bare = Reached {
        crosspond: None,
        ..reached()
    };
    let standing = block_on(chain::standing(&node(&client, &host), bare, ME)).expect("read");
    assert!(standing.links.is_empty());
    assert!(standing.models.is_empty());
    assert!(standing.leaves());
}

#[test]
fn beside_others_only_the_models_sealed_to_this_node_are_taken() {
    let host = Fake::answering(&[
        ("valset validators", json!({"validators": ["abcd", "ef01"]})),
        (
            "crosspond relays",
            json!({"relays": {"relays": [], "next": null}}),
        ),
        ("crosspond ports", json!({"ports": []})),
        (
            "model accounts",
            json!({"accounts": {"items": [
            {"account": {"provider": "anthropic", "name": "here", "owner": ME, "node": "abcd"}},
            {"account": {"provider": "anthropic", "name": "elsewhere", "owner": ME, "node": "ef01"}},
        ], "next": null}}),
        ),
    ]);
    let client = unreached();
    let standing = block_on(chain::standing(&node(&client, &host), reached(), ME)).expect("read");
    let here = Model {
        provider: "anthropic".to_owned(),
        name: "here".to_owned(),
    };
    assert_eq!(standing.models, vec![here]);
}

#[test]
fn the_request_is_posted_once_under_its_id_in_the_links_pond_room() {
    let host = Fake::default().refusing(
        "ducktape-industries/conversations post_text",
        "already_exists",
    );
    let client = unreached();
    let posted = block_on(ask_peer(&node(&client, &host), ME, &link(4))).expect("posted");
    assert_eq!(posted, "teardown-5-4");
    let sent = host.sent();
    assert_eq!(
        sent[0].1.pointer("/post_text/at/resource/id"),
        Some(&json!("pond@4"))
    );
}

#[test]
fn a_link_closes_only_once_the_other_network_took_the_request() {
    let owed = json!({"deliveries": [["teardown-5-4", "owed"]]});
    let delivered = json!({"deliveries": [["teardown-5-4", "delivered"]]});
    let host = Fake::answering(&[
        ("chat deliveries", owed),
        ("crosspond link", open_link()),
        ("crosspond holder", json!({"holder": {"account": ME}})),
    ]);
    let client = unreached();
    let at = node(&client, &host);
    let waiting = block_on(close_when_delivered(&at, &reached(), ME, 4, "teardown-5-4"));
    assert_eq!(waiting, Ok(None));
    assert!(host.sent().is_empty());
    let host = Fake::answering(&[
        ("chat deliveries", delivered),
        ("crosspond link", open_link()),
        ("crosspond holder", json!({"holder": {"account": ME}})),
    ])
    .once_sent(1, "crosspond link", closed_link());
    let at = node(&client, &host);
    let closed = block_on(close_when_delivered(&at, &reached(), ME, 4, "teardown-5-4"));
    assert_eq!(closed, Ok(Some(Ended::Done)));
    assert_eq!(
        host.sent()[0],
        ("crosspond".to_owned(), json!({"close": {"link": 4}}))
    );
}

#[test]
fn a_refused_request_reads_as_the_other_networks_reason() {
    let refused = json!({"deliveries": [["teardown-5-4", {"refused": {"reason": "not_found", "sentence": "no such room"}}]]});
    let host = Fake::answering(&[("chat deliveries", refused)]);
    let client = unreached();
    let said = block_on(delivery(&node(&client, &host), 4, "teardown-5-4"));
    assert_eq!(said, Ok(Delivery::Refused("no such room".to_owned())));
}

#[test]
fn a_link_the_vote_holds_is_closed_by_the_validators_vote() {
    let host = Fake::answering(&[
        ("crosspond link", open_link()),
        ("crosspond holder", json!({"holder": "vote"})),
    ])
    .once_sent(1, "crosspond link", closed_link());
    let client = unreached();
    let closed = block_on(close_link(&node(&client, &host), &reached(), ME, 4));
    assert_eq!(closed, Ended::Done);
    let (program, vote) = host.sent().remove(0);
    assert_eq!(program, "valset");
    assert_eq!(vote.pointer("/vote/role/role"), Some(&json!("crosspond")));
}

#[test]
fn a_vote_that_is_only_counted_leaves_the_link_open_and_says_so() {
    let host = Fake::answering(&[
        ("crosspond link", open_link()),
        ("crosspond holder", json!({"holder": "vote"})),
    ]);
    let client = unreached();
    let closed = block_on(close_link(&node(&client, &host), &reached(), ME, 4));
    assert!(matches!(closed, Ended::Refused(_)));
}

#[test]
fn a_model_account_already_gone_reads_as_gone() {
    let host = Fake::default().refusing("model remove", "not_found");
    let client = unreached();
    let model = Model {
        provider: "anthropic".to_owned(),
        name: "mine".to_owned(),
    };
    assert_eq!(
        block_on(remove_model(&node(&client, &host), &model)),
        Ended::Gone
    );
}

#[test]
fn keys_are_not_deleted_while_the_chain_is_unread_unless_its_steps_are_confirmed_undone() {
    let profile = Place {
        what: What::Profile(PathBuf::from("/profiles/ending")),
        present: true,
        bytes: 10,
    };
    let keys = Place {
        what: What::Keys(PathBuf::from("/remotes/ending")),
        present: true,
        bytes: 10,
    };
    let device_key = Place {
        what: What::DeviceKey("ending".to_owned()),
        present: true,
        bytes: 0,
    };
    let desk = Desk::default();
    let planned = Plan {
        ends: ending(),
        chain: OnChain::Unreadable("no answer".to_owned()),
        node: Some(workspace_at(NODE)),
        places: vec![profile, keys, device_key],
    };
    assert!(block_on(remove_local(&desk, &planned, Consent::Plan)).is_err());
    assert!(desk.done().is_empty());
    let removed = block_on(remove_local(&desk, &planned, Consent::PlanWithChainUndone));
    let order: Vec<What> = removed
        .expect("removed")
        .into_iter()
        .map(|(what, _)| what)
        .collect();
    assert_eq!(
        order,
        vec![
            What::Workspace(PathBuf::from(NODE)),
            What::Keys(PathBuf::from("/remotes/ending")),
            What::DeviceKey("ending".to_owned()),
            What::Profile(PathBuf::from("/profiles/ending")),
        ]
    );
}

#[test]
fn no_node_of_this_network_here_has_nothing_to_stop() {
    let desk = Desk::default();
    let planned = Plan {
        ends: ending(),
        chain: OnChain::Elsewhere,
        node: None,
        places: Vec::new(),
    };
    assert_eq!(block_on(stop_node(&desk, &planned)), Ended::Gone);
    assert!(desk.done().is_empty());
}
