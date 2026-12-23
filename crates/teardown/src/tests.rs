//! What the chain steps read and send, against the programs a founded network runs.

use ducktape_locale::Phrase;
use futures::executor::block_on;
use serde_json::{Value, json};

use crate::chain::{self, delivery, remove_model};
use crate::fake::{Desk, Fake, NODE, Told, reach, standing, unhex, unreached};
use crate::{
    AccountKeys, Chain, Delivery, Ended, Held, Link, Model, OnChain, Place, Reached, Seat,
    Standing, State, What, Why, close_link, close_when_delivered, plan,
};

const ME: u64 = 5;
const ALONE: &[&str] = &["abcd"];
const BESIDE: &[&str] = &["abcd", "ef01"];
const WITHOUT: &[&str] = &["ef01"];

fn ending() -> Chain {
    Chain {
        name: "ending".to_owned(),
        founded: 1_796_000_000_000,
        genesis: None,
    }
}

fn reached() -> Reached {
    standing(Seat::Member).reached
}

fn held(role: &str) -> Value {
    json!({"membership": {"key": "abcd", "role": role}})
}

fn validated_by_others(membership: Value) -> Fake {
    Fake::answering(&[
        ("valset validators", json!({"validators": WITHOUT})),
        ("valset membership", membership),
        ("ducktape-industries/model accounts", no_models()),
    ])
}

fn link(id: u64, confirmed: bool) -> Link {
    Link {
        id,
        name: "other".to_owned(),
        confirmed,
    }
}

fn model(name: &str) -> Model {
    Model {
        provider: "anthropic".to_owned(),
        name: name.to_owned(),
    }
}

fn open_link() -> Value {
    json!({"link": {"closed": false, "name": "other", "peer": 9}})
}

fn closed_link() -> Value {
    json!({"link": {"closed": true, "name": "other", "peer": 9}})
}

fn no_models() -> Value {
    json!({"accounts": {"items": [], "next": null}})
}

fn read(host: &Fake, told: &Told) -> Result<Standing, Why> {
    let client = unreached();
    let reach = reach(&client, host, told);
    block_on(chain::standing(&reach, reached(), unhex("abcd")))
}

#[test]
fn a_network_whose_node_runs_on_another_computer_leaves_the_chain_alone() {
    let other = Chain {
        name: "ending".to_owned(),
        founded: 1,
        genesis: None,
    };
    let keys = Place {
        what: What::Keys("/remotes/ending".into()),
        present: true,
        bytes: 1,
    };
    let desk = Desk {
        places: vec![keys],
        ..Desk::running(&[(other, NODE)])
    };
    let locked = || Err(Phrase::as_is("the key is locked"));
    let planned = block_on(plan(&desk, locked(), &ending(), None)).expect("a plan");
    assert_eq!(planned.chain, OnChain::Elsewhere);
    assert_eq!(planned.node, None);
    assert_eq!(planned.account, AccountKeys::Unread(Why::Logged));
}

#[test]
fn a_node_kept_for_a_founding_before_its_genesis_holds_no_chain_to_leave() {
    let desk = Desk::default();
    let kept = Some(NODE.into());
    let planned = block_on(plan(&desk, Err(Phrase::default()), &ending(), kept)).expect("a plan");
    assert_eq!(planned.chain, OnChain::Unstarted);
    assert_eq!(planned.account, AccountKeys::Unneeded);
    assert!(planned.node.is_some());
    assert!(!planned.unread());
}

#[test]
fn what_this_computer_cannot_tell_is_said_and_keeps_nothing_else_from_going() {
    let keys = Place {
        what: What::Keys("/remotes/ending".into()),
        present: true,
        bytes: 1,
    };
    let desk = Desk {
        unsaid: vec![(NODE.into(), Phrase::as_is("it does not decode"))],
        places: vec![keys.clone()],
        unlisted: Some(Phrase::as_is("no permission")),
        ..Desk::default()
    };
    let locked = || Err(Phrase::as_is("the key is locked"));
    let planned = block_on(plan(&desk, locked(), &ending(), None)).expect("a plan");
    assert_eq!(planned.chain, OnChain::Elsewhere);
    assert_eq!(planned.node, None);
    assert_eq!(planned.places, vec![keys]);
    assert_eq!(planned.untold.places, vec![Why::Logged]);
    let unsaid = &planned.untold.workspaces[0];
    assert_eq!(unsaid.workspace.path, std::path::PathBuf::from(NODE));
    assert_eq!(unsaid.why, Why::Logged);
    let kept = Some(NODE.into());
    let founding = block_on(plan(&desk, locked(), &ending(), kept)).expect("a plan");
    assert_eq!(founding.chain, OnChain::Unreadable(Why::Logged));
    assert!(founding.node.is_some());
    assert!(founding.untold.workspaces.is_empty());
}

#[test]
fn a_network_that_cannot_be_asked_is_unreadable() {
    let desk = Desk::running(&[(ending(), NODE)]);
    let locked = Err(Phrase::as_is("the key is locked"));
    let planned = block_on(plan(&desk, locked, &ending(), None)).expect("a plan");
    assert_eq!(planned.chain, OnChain::Unreadable(Why::Logged));
    assert!(planned.unread());
    assert!(planned.node.is_some());
}

#[test]
fn the_one_validator_ends_the_network_with_its_open_links_and_the_models_it_added() {
    let host = Fake::answering(&[
        ("valset validators", json!({"validators": ALONE})),
        (
            "crosspond relays",
            json!({"relays": {"relays": [[1, []], [2, []]], "next": null}}),
        ),
        ("crosspond ports", json!({"ports": [["chat", [2, 3]]]})),
        ("crosspond link", open_link()),
        (
            "ducktape-industries/model accounts",
            json!({"accounts": {"items": [
            {"account": {"provider": "anthropic", "name": "mine", "owner": ME, "node": "ff"}},
            {"account": {"provider": "anthropic", "name": "theirs", "owner": 6, "node": "ff"}},
        ], "next": null}}),
        ),
    ]);
    let standing = read(&host, &Told::default()).expect("read");
    assert!(standing.ends_network());
    assert!(!standing.leaves());
    let links = standing.links.expect("the links");
    let ids: Vec<u64> = links.iter().map(|link| link.id).collect();
    assert_eq!(ids, vec![1, 2, 3]);
    assert_eq!(standing.models, Ok(vec![model("mine")]));
}

#[test]
fn a_validator_beside_others_leaves_with_the_models_sealed_to_it_and_closes_no_link() {
    let host = Fake::answering(&[
        ("valset validators", json!({"validators": BESIDE})),
        ("valset membership", held("validator")),
        (
            "ducktape-industries/model accounts",
            json!({"accounts": {"items": [
            {"account": {"provider": "anthropic", "name": "here", "owner": ME, "node": "abcd"}},
            {"account": {"provider": "anthropic", "name": "elsewhere", "owner": ME, "node": "ef01"}},
        ], "next": null}}),
        ),
    ]);
    let standing = read(&host, &Told::default()).expect("read");
    assert!(standing.leaves());
    assert_eq!(standing.links, Ok(Vec::new()));
    assert_eq!(standing.models, Ok(vec![model("here")]));
}

#[test]
fn links_or_models_that_do_not_read_leave_the_seat_known() {
    let alone = Fake::answering(&[
        ("valset validators", json!({"validators": ALONE})),
        ("ducktape-industries/model accounts", no_models()),
    ])
    .refusing("crosspond relays", abi::reason::INVALID_INPUT);
    let standing = read(&alone, &Told::default()).expect("the validators were read");
    assert!(standing.ends_network());
    assert!(standing.links.is_err());
    assert!(standing.models.is_ok());
    let beside = Fake::answering(&[
        ("valset validators", json!({"validators": BESIDE})),
        ("valset membership", held("validator")),
    ])
    .refusing(
        "ducktape-industries/model accounts",
        abi::reason::INVALID_INPUT,
    );
    let standing = read(&beside, &Told::default()).expect("the validators were read");
    assert!(standing.leaves());
    assert!(standing.models.is_err());
}

#[test]
fn a_network_without_a_model_program_has_no_models_and_its_validator_still_leaves() {
    let host = Fake::answering(&[
        ("valset validators", json!({"validators": BESIDE})),
        ("valset membership", held("validator")),
    ])
    .refusing(
        "ducktape-industries/model accounts",
        abi::reason::UNKNOWN_PROGRAM,
    );
    let standing = read(&host, &Told::default()).expect("read");
    assert_eq!(standing.models, Ok(Vec::new()));
    assert!(standing.leaves());
}

#[test]
fn a_validator_voted_down_to_resident_leaves_whether_or_not_its_votes_were_heard() {
    let demoted = validated_by_others(held("resident"));
    for told in [
        Told::seating(&[BESIDE]),
        Told::seating(&[BESIDE]).voting(),
        Told::seating(&[WITHOUT]),
    ] {
        let standing = read(&demoted, &told).expect("read");
        assert_eq!(standing.seat, Seat::Member);
        assert!(standing.leaves());
    }
}

#[test]
fn a_node_that_left_is_leaving_until_its_epoch_closes() {
    let left = validated_by_others(json!({"membership": null}));
    let seat = |told: Told| read(&left, &told).expect("read").seat;
    assert_eq!(seat(Told::seating(&[BESIDE])), Seat::Leaving);
    assert_eq!(seat(Told::seating(&[BESIDE]).voting()), Seat::Leaving);
    assert_eq!(seat(Told::seating(&[WITHOUT])), Seat::None);
}

#[test]
fn a_membership_that_does_not_read_is_never_taken_for_none() {
    let unsaid = validated_by_others(json!({}));
    assert!(read(&unsaid, &Told::seating(&[WITHOUT])).is_err());
}

#[test]
fn a_node_is_let_go_once_neither_valset_nor_the_epoch_holds_it_and_no_later_block_is_needed() {
    let client = unreached();
    let handed_over = |host: &Fake, told: &Told| {
        let reach = reach(&client, host, told);
        block_on(chain::handed_over(&reach, &standing(Seat::Member)))
    };
    let left = validated_by_others(json!({"membership": null}));
    let told = Told::seating(&[BESIDE, BESIDE, WITHOUT]);
    assert_eq!(handed_over(&left, &told), Ok(()));
    assert_eq!(told.heard(), 2);
    let halted = Told::seating(&[BESIDE, BESIDE]);
    assert!(handed_over(&left, &halted).is_err());
    let enrolled_since = validated_by_others(held("resident"));
    let told = Told::seating(&[WITHOUT, WITHOUT]);
    assert!(handed_over(&enrolled_since, &told).is_err());
}

#[test]
fn the_only_key_of_an_account_is_told_from_one_of_several() {
    let account = |keys: Value| {
        Fake::answering(&[(
            "identity get",
            json!({"account": {"number": ME, "control": {"user": {"keys": keys}}}}),
        )])
    };
    let held = |host: &Fake, kept: &[&str]| {
        let client = unreached();
        let told = Told::default();
        let reach = reach(&client, host, &told);
        let kept: Vec<String> = kept.iter().map(|key| (*key).to_owned()).collect();
        block_on(chain::account_keys(&reach.node, &reached(), &kept)).expect("read")
    };
    let two = account(json!([{"key": "0a"}, {"key": "0b"}]));
    assert_eq!(held(&two, &["0a"]), AccountKeys::Others);
    assert_eq!(held(&two, &["0a", "0b"]), AccountKeys::Only);
    let one = account(json!([{"key": "0a"}]));
    assert_eq!(held(&one, &["0a"]), AccountKeys::Only);
}

#[test]
fn the_request_is_posted_once_under_its_id_in_the_links_pond_room() {
    let host = Fake::default().refusing(
        "ducktape-industries/conversations post_text",
        "already_exists",
    );
    let client = unreached();
    let told = Told::default();
    let reach = reach(&client, &host, &told);
    let state = block_on(chain::ask_or_close(&reach.node, &reached(), &link(4, true)));
    assert_eq!(state, State::Held(Held::Asked("teardown-5-4".to_owned())));
    let sent = host.sent();
    assert_eq!(
        sent[0].1.pointer("/post_text/at/resource/id"),
        Some(&json!("pond@4"))
    );
}

#[test]
fn a_link_whose_holder_cannot_be_asked_is_held_and_one_without_a_holder_closes_at_once() {
    let host = Fake::answering(&[
        ("crosspond link", open_link()),
        ("crosspond holder", json!({"holder": {"account": ME}})),
    ])
    .refusing("ducktape-industries/conversations post_text", "not_found")
    .once_sent(2, "crosspond link", closed_link());
    let client = unreached();
    let told = Told::default();
    let reach = reach(&client, &host, &told);
    let unasked = block_on(chain::ask_or_close(&reach.node, &reached(), &link(4, true)));
    assert!(matches!(unasked, State::Held(Held::Unasked(_))));
    let closed = block_on(chain::ask_or_close(
        &reach.node,
        &reached(),
        &link(4, false),
    ));
    assert_eq!(closed, State::Ended(Ended::Done));
}

#[test]
fn a_link_closes_only_once_the_other_network_took_the_request() {
    let carried = |word: &str| {
        Fake::answering(&[
            (
                "ducktape-industries/chat deliveries",
                json!({"deliveries": [["teardown-5-4", word]]}),
            ),
            ("crosspond link", open_link()),
            ("crosspond holder", json!({"holder": {"account": ME}})),
        ])
        .once_sent(1, "crosspond link", closed_link())
    };
    let client = unreached();
    let told = Told::default();
    let close = |host: &Fake| {
        let reach = reach(&client, host, &told);
        block_on(close_when_delivered(
            &reach.node,
            &reached(),
            4,
            "teardown-5-4",
        ))
    };
    let owed = carried("owed");
    assert_eq!(close(&owed), Ok(None));
    assert!(owed.sent().is_empty());
    let delivered = carried("delivered");
    assert_eq!(close(&delivered), Ok(Some(Ended::Done)));
    assert_eq!(
        delivered.sent()[0],
        ("crosspond".to_owned(), json!({"close": {"link": 4}}))
    );
}

#[test]
fn a_refused_request_reads_as_the_other_networks_reason() {
    let refused = json!({"deliveries": [["teardown-5-4", {"refused": {"reason": "not_found", "sentence": "no such room"}}]]});
    let host = Fake::answering(&[("ducktape-industries/chat deliveries", refused)]);
    let client = unreached();
    let told = Told::default();
    let reach = reach(&client, &host, &told);
    let said = block_on(delivery(&reach.node, 4, "teardown-5-4"));
    assert_eq!(said, Ok(Delivery::Refused("no such room".to_owned())));
}

#[test]
fn a_link_the_vote_holds_is_closed_by_the_validators_vote_and_one_only_counted_stays_open() {
    let held = || {
        Fake::answering(&[
            ("crosspond link", open_link()),
            ("crosspond holder", json!({"holder": "vote"})),
        ])
    };
    let client = unreached();
    let told = Told::default();
    let close = |host: &Fake| {
        let reach = reach(&client, host, &told);
        block_on(close_link(&reach.node, &reached(), 4))
    };
    let passed = held().once_sent(1, "crosspond link", closed_link());
    assert_eq!(close(&passed), Ended::Done);
    let (program, vote) = passed.sent().remove(0);
    assert_eq!(program, "valset");
    assert_eq!(vote.pointer("/vote/role/role"), Some(&json!("crosspond")));
    assert_eq!(close(&held()), Ended::Refused(Why::OthersDecide));
}

#[test]
fn a_model_account_already_gone_reads_as_gone() {
    let host = Fake::default().refusing("ducktape-industries/model remove", "not_found");
    let client = unreached();
    let told = Told::default();
    let reach = reach(&client, &host, &told);
    let removed = block_on(remove_model(&reach.node, &model("mine")));
    assert_eq!(removed, Ended::Gone);
}

#[test]
fn a_step_that_may_have_run_says_so_and_trying_it_again_reads_what_the_network_holds() {
    let client = unreached();
    let told = Told::default();
    let open = [
        ("crosspond link", open_link()),
        ("crosspond holder", json!({"holder": {"account": ME}})),
    ];
    let close = |host: &Fake| {
        let reach = reach(&client, host, &told);
        block_on(close_link(&reach.node, &reached(), 4))
    };
    let untold = Fake::answering(&open).doubting("crosspond close");
    assert_eq!(close(&untold), Ended::Refused(Why::InDoubt));
    let ran = Fake::answering(&[("crosspond link", closed_link())]);
    assert_eq!(close(&ran), Ended::Gone);
    assert!(ran.sent().is_empty(), "closed twice");
    let refused = Fake::answering(&open).refusing("crosspond close", "wrong_state");
    assert_eq!(close(&refused), Ended::Refused(Why::Logged));

    let remove = "ducktape-industries/model remove";
    let removes = |host: Fake| {
        let reach = reach(&client, &host, &told);
        block_on(remove_model(&reach.node, &model("mine")))
    };
    let untold = removes(Fake::default().doubting(remove));
    assert_eq!(untold, Ended::Refused(Why::InDoubt));
    let gone = removes(Fake::default().refusing(remove, "not_found"));
    assert_eq!(gone, Ended::Gone);
}

#[test]
fn a_request_that_may_have_been_posted_is_followed_and_not_called_unasked() {
    let host = Fake::default().doubting("ducktape-industries/conversations post_text");
    let client = unreached();
    let told = Told::default();
    let reach = reach(&client, &host, &told);
    let state = block_on(chain::ask_or_close(&reach.node, &reached(), &link(4, true)));
    assert_eq!(state, State::Held(Held::Asked("teardown-5-4".to_owned())));
}
