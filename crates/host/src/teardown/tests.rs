//! What a plan reads of this computer and of the network, and what closing the links of a network that ends sends.

use std::path::PathBuf;

use futures::channel::mpsc;
use futures::executor::block_on;
use serde_json::json;

use super::chain::{Reached, account_keys, closed, goes_on, hears_of, links_of};
use super::fake::{
    Desk, Fake, Heard, NODE, ending, link, reach, standing, unreached, workspace_at,
};
use super::*;

const ME: u64 = 5;

fn founded() -> Reached {
    Reached {
        valset: "valset".to_owned(),
        crosspond: Some("crosspond".to_owned()),
        identity: "identity".to_owned(),
        me: Some(ME),
    }
}

fn keys() -> Place {
    Place {
        what: What::Keys("/remotes/ending".into()),
        present: true,
        bytes: 1,
    }
}

fn halo() -> Place {
    Place {
        what: What::Halo("/halos/ending-1".into()),
        present: true,
        bytes: 1,
    }
}

fn planned(desk: &Desk, kept: Option<PathBuf>) -> Plan {
    let locked = Err(Phrase::as_is("the key is locked"));
    block_on(plan(desk, locked, &ending(), kept)).expect("a plan")
}

fn listed(links: &[(u64, &str, bool)]) -> serde_json::Value {
    let row = |(link, name, closed): &(u64, &str, bool)| json!({"link": link, "name": name, "closed": closed});
    let links: Vec<_> = links.iter().map(row).collect();
    json!({"links": {"links": links, "next": null}})
}

fn unheard(links: &[u64]) -> serde_json::Value {
    json!({"linked": {"links": links, "next": null}})
}

fn closes(host: &Fake, blocks: usize) -> (Result<Ended, Why>, Vec<Vec<String>>) {
    let (client, heard) = (unreached(), Heard(blocks));
    let reach = reach(&client, host, &heard);
    let (tells, heard) = mpsc::unbounded();
    let ended = block_on(closed(&reach, &founded(), &tells));
    (ended, waited(heard))
}

fn says_its_end(host: &Fake, blocks: usize) -> (Result<Ended, Why>, usize) {
    let (client, heard) = (unreached(), Heard(blocks));
    let reach = reach(&client, host, &heard);
    let (tells, heard) = mpsc::unbounded();
    let ended = block_on(super::chain::told(&reach, &founded(), &tells));
    (ended, waited(heard).len())
}

fn waited(mut heard: mpsc::UnboundedReceiver<Told>) -> Vec<Vec<String>> {
    let mut named = Vec::new();
    while let Ok(told) = heard.try_recv() {
        match told {
            Told::Waits(names) => named.push(names),
            Told::LetGo => panic!("what the network hears lets no node go"),
        }
    }
    named
}

#[test]
fn a_network_nothing_here_is_of_loses_only_this_computers_keys() {
    let other = Chain {
        founded: 2,
        ..ending()
    };
    let desk = Desk {
        places: vec![keys()],
        ..Desk::running(&[(other, NODE)])
    };
    let planned = planned(&desk, None);
    assert_eq!(planned.chain, OnChain::Elsewhere);
    assert_eq!(planned.ending(), Ending::Keys);
    assert_eq!(planned.node, None);
    assert_eq!(planned.account, AccountKeys::Unread(Why::Logged));
}

#[test]
fn a_halo_the_app_runs_here_is_a_computer_of_the_network_though_no_node_is() {
    let desk = |counted| Desk {
        places: vec![keys(), halo()],
        counted,
        ..Desk::default()
    };
    let listed = planned(&desk(Ok(Counted::In)), None);
    assert_eq!(listed.chain, OnChain::Read(standing(Counted::In)));
    assert_eq!(listed.ending(), Ending::Member);
    let unlisted = planned(&desk(Ok(Counted::Out)), None);
    assert_eq!(unlisted.ending(), Ending::Member, "its halo goes too");
    let unasked = planned(&desk(Err(Why::Logged)), None);
    assert_eq!(unasked.chain, OnChain::Unreadable(Why::Logged));
    assert_eq!(unasked.ending(), Ending::Member);
    assert!(unasked.unread());
}

#[test]
fn a_node_kept_for_a_founding_before_its_genesis_holds_no_chain_to_leave() {
    let planned = planned(&Desk::default(), Some(NODE.into()));
    assert_eq!(planned.chain, OnChain::Unstarted);
    assert_eq!(planned.account, AccountKeys::Unneeded);
    assert!(planned.node.is_some());
    assert!(!planned.unread());
}

#[test]
fn what_this_computer_cannot_tell_is_said_and_keeps_nothing_else_from_going() {
    let desk = Desk {
        unsaid: vec![(NODE.into(), Phrase::as_is("it does not decode"))],
        places: vec![keys()],
        unlisted: Some(Phrase::as_is("no permission")),
        ..Desk::default()
    };
    let told = planned(&desk, None);
    assert_eq!(told.chain, OnChain::Elsewhere);
    assert_eq!(told.node, None);
    assert_eq!(told.places, vec![keys()]);
    assert_eq!(told.untold.places, vec![Why::Logged]);
    let unsaid = &told.untold.workspaces[0];
    assert_eq!(unsaid.workspace.path, PathBuf::from(NODE));
    assert_eq!(unsaid.why, Why::Logged);
    let founding = planned(&desk, Some(NODE.into()));
    assert_eq!(founding.chain, OnChain::Unreadable(Why::Logged));
    assert!(founding.node.is_some());
    assert!(founding.untold.workspaces.is_empty());
}

#[test]
fn a_node_that_cannot_ask_its_network_is_unreadable_and_a_last_one_ends_what_it_cannot_read() {
    let desk = |counted| Desk {
        counted,
        ..Desk::running(&[(ending(), NODE)])
    };
    let unasked = planned(&desk(Err(Why::Logged)), None);
    assert_eq!(unasked.chain, OnChain::Unreadable(Why::Logged));
    assert!(unasked.node.is_some());
    let last = planned(&desk(Ok(Counted::Last)), None);
    let links_unread = Standing {
        links: Err(Why::Logged),
        hears: Err(Why::Logged),
        ..standing(Counted::Last)
    };
    assert_eq!(last.chain, OnChain::Read(links_unread));
    assert!(last.unread() && last.leaves_all_untold());
    let beside_others = planned(&desk(Ok(Counted::In)), None);
    assert!(
        !beside_others.unread(),
        "its links are none of its business"
    );
}

#[test]
fn a_plan_names_its_ending_by_what_the_network_counts_the_node_as() {
    let ends_as = |chain| {
        let plan = Plan {
            network: ending(),
            chain,
            account: AccountKeys::Unneeded,
            node: Some(workspace_at(NODE)),
            places: Vec::new(),
            untold: Untold::default(),
        };
        plan.ending()
    };
    let counted = |counted| ends_as(OnChain::Read(standing(counted)));
    assert_eq!(counted(Counted::Last), Ending::Node);
    assert_eq!(counted(Counted::In), Ending::Member);
    assert_eq!(counted(Counted::Awaited), Ending::Member);
    assert_eq!(counted(Counted::Out), Ending::Member);
    assert_eq!(ends_as(OnChain::Unreadable(Why::Logged)), Ending::Node);
}

#[test]
fn before_a_plan_this_computer_tells_a_node_and_a_halo_it_runs_from_keys_alone() {
    let tells = |desk: &Desk| block_on(ending_as_this_computer_tells(desk, &ending()));
    assert_eq!(tells(&Desk::running(&[(ending(), NODE)])), Ok(Ending::Node));
    let other = Chain {
        founded: 2,
        ..ending()
    };
    let runs_another = Desk {
        places: vec![keys()],
        ..Desk::running(&[(other.clone(), NODE)])
    };
    assert_eq!(tells(&runs_another), Ok(Ending::Keys));
    let runs_a_halo = Desk {
        places: vec![keys(), halo()],
        ..Desk::running(&[(other, NODE)])
    };
    assert_eq!(tells(&runs_a_halo), Ok(Ending::Member));
}

#[test]
fn the_only_key_of_an_account_is_told_from_one_of_several() {
    let held = |keys: serde_json::Value, kept: &[&str]| {
        let account = json!({"account": {"number": ME, "control": {"user": {"keys": keys}}}});
        let host = Fake::answering(&[("identity get", account)]);
        let (client, heard) = (unreached(), Heard::default());
        let reach = reach(&client, &host, &heard);
        let kept: Vec<String> = kept.iter().map(|key| (*key).to_owned()).collect();
        block_on(account_keys(&reach.node, &founded(), &kept)).expect("read")
    };
    let two = json!([{"key": "0a"}, {"key": "0b"}]);
    assert_eq!(held(two.clone(), &["0a"]), AccountKeys::Others);
    assert_eq!(held(two, &["0a", "0b"]), AccountKeys::Only);
    assert_eq!(held(json!([{"key": "0a"}]), &["0a"]), AccountKeys::Only);
}

#[test]
fn the_links_that_end_are_the_open_ones_and_those_the_other_end_has_not_heard_closed() {
    let host = Fake::answering(&[
        (
            "crosspond links",
            listed(&[(1, "pond", false), (2, "lake", true), (3, "gone", true)]),
        ),
        ("crosspond untold", unheard(&[2])),
    ]);
    let (client, heard) = (unreached(), Heard::default());
    let reach = reach(&client, &host, &heard);
    let left = block_on(links_of(&reach.node, &founded())).expect("the links");
    let closed_here = Link {
        closed: true,
        ..link(2, "lake")
    };
    assert_eq!(left, vec![link(1, "pond"), closed_here]);
}

#[test]
fn a_network_the_vote_links_closes_every_link_by_one_vote_and_waits_until_each_is_heard() {
    let host = Fake::answering(&[
        (
            "crosspond links",
            listed(&[(1, "pond", false), (2, "lake", false)]),
        ),
        ("crosspond untold", unheard(&[])),
        ("crosspond holder", json!({"holder": "vote"})),
    ])
    .once_sent(
        1,
        "crosspond links",
        listed(&[(1, "pond", true), (2, "lake", true)]),
    )
    .once_sent(1, "crosspond untold", unheard(&[2]));
    let (ended, waited) = closes(&host, 2);
    assert!(ended.is_err(), "ended before lake heard it: {ended:?}");
    assert_eq!(waited, vec![vec!["lake".to_owned()]; 3]);
    let sent = host.sent();
    assert_eq!(sent.len(), 1, "one vote closes them all: {sent:?}");
    let (program, vote) = &sent[0];
    assert_eq!(program, "valset");
    assert_eq!(vote.pointer("/vote/role/role"), Some(&json!("crosspond")));
    let op = noded_client::hex::hex_encode(b"\"close_all\"");
    assert_eq!(vote.pointer("/vote/role/op"), Some(&json!(op)));
}

#[test]
fn whoever_holds_the_links_closes_them_by_their_own_op_and_it_ends_once_all_heard() {
    let host = Fake::answering(&[
        ("crosspond links", listed(&[(1, "pond", false)])),
        ("crosspond untold", unheard(&[])),
        ("crosspond holder", json!({"holder": {"account": ME}})),
    ])
    .once_sent(1, "crosspond links", listed(&[(1, "pond", true)]));
    let (ended, waited) = closes(&host, 0);
    assert_eq!(ended, Ok(Ended::Done));
    assert!(waited.is_empty(), "{waited:?}");
    let sent = vec![("crosspond".to_owned(), json!("close_all"))];
    assert_eq!(host.sent(), sent);
}

#[test]
fn links_closed_before_are_waited_for_and_not_closed_again() {
    let host = Fake::answering(&[
        ("crosspond links", listed(&[(1, "pond", true)])),
        ("crosspond untold", unheard(&[1])),
    ]);
    let (ended, waited) = closes(&host, 0);
    assert_eq!(ended, Err(Why::Logged), "the node told no more blocks");
    assert_eq!(waited, vec![vec!["pond".to_owned()]]);
    assert!(host.sent().is_empty());
}

#[test]
fn a_network_from_before_that_op_closes_each_link_and_never_knows_who_heard() {
    let host = Fake::answering(&[
        (
            "crosspond links",
            listed(&[(1, "pond", false), (2, "lake", false)]),
        ),
        ("crosspond holder", json!({"holder": {"accounts": [ME]}})),
    ])
    .before("crosspond close_all")
    .once_sent(
        2,
        "crosspond links",
        listed(&[(1, "pond", true), (2, "lake", true)]),
    );
    let (ended, _) = closes(&host, 0);
    assert_eq!(ended, Ok(Ended::Unknown));
    let close = |link: u64| ("crosspond".to_owned(), json!({"close": {"link": link}}));
    assert_eq!(host.sent(), vec![close(1), close(2)]);
}

#[test]
fn a_refused_close_says_so_and_one_that_may_have_run_is_told_apart() {
    let open = || {
        Fake::answering(&[
            ("crosspond links", listed(&[(1, "pond", false)])),
            ("crosspond untold", unheard(&[])),
            ("crosspond holder", json!({"holder": {"account": ME}})),
        ])
    };
    let refused = open().refusing("crosspond close_all", "wrong_state");
    assert_eq!(closes(&refused, 0).0, Err(Why::Logged));
    let untold = open().doubting("crosspond close_all");
    assert_eq!(closes(&untold, 0).0, Err(Why::InDoubt));
}

fn its_end(ended: serde_json::Value) -> serde_json::Value {
    json!({"settings": {"ended": ended}})
}

#[test]
fn a_network_is_said_to_be_over_by_one_vote_and_waits_until_everybody_was_told() {
    let ended = |told: bool| its_end(json!({"by": ME, "at": 7, "height": 3, "told": told}));
    let host = Fake::answering(&[("valset settings", its_end(json!(null)))]);
    let host = host.once_sent(1, "valset settings", ended(false));
    let (untold, waited) = says_its_end(&host, 2);
    assert!(untold.is_err(), "ended before they were told: {untold:?}");
    assert_eq!(waited, 3);
    let vote = json!({"vote": {"end": {"ended": true}}});
    assert_eq!(host.sent(), vec![("valset".to_owned(), vote)]);

    let said_before = Fake::answering(&[("valset settings", ended(true))]);
    assert_eq!(says_its_end(&said_before, 0), (Ok(Ended::Done), 0));
    assert!(said_before.sent().is_empty(), "it is over already");

    let waits_for_other_votes = Fake::answering(&[("valset settings", its_end(json!(null)))]);
    let (unsaid, waited) = says_its_end(&waits_for_other_votes, 9);
    assert_eq!((unsaid, waited), (Err(Why::OthersApprove), 0));
}

#[test]
fn a_network_that_ended_goes_on_by_one_vote_and_says_why_it_would_not() {
    let goes_on = |host: &Fake| {
        let (client, heard) = (unreached(), Heard::default());
        let reach = reach(&client, host, &heard);
        block_on(goes_on(&reach.node, &founded()))
    };
    let settings = |ended| Fake::answering(&[("valset settings", its_end(ended))]);
    let host = settings(json!(null));
    assert_eq!(goes_on(&host), Ok(()));
    let vote = json!({"vote": {"end": {"ended": false}}});
    assert_eq!(host.sent(), vec![("valset".to_owned(), vote)]);
    let refused = Fake::default().refusing("valset vote", "wrong_state");
    assert_eq!(goes_on(&refused), Err(Why::Logged));
    let waits_for_other_votes = settings(json!({"by": ME, "at": 7, "told": true}));
    assert_eq!(goes_on(&waits_for_other_votes), Err(Why::OthersApprove));
}

#[test]
fn who_hears_of_the_end_is_everybody_else_or_the_other_devices_of_who_ends_it() {
    let people = |all: u64, names: &[(u64, &str)]| {
        let row = |(number, name): &(u64, &str)| json!({"number": number, "name": name});
        let items: Vec<_> = names.iter().map(row).collect();
        json!({"listed": {"accounts": {"items": items, "next": null}, "all": all}})
    };
    let keys = json!([{"key": "0a"}, {"key": "0b"}]);
    let account = json!({"account": {"number": ME, "control": {"user": {"keys": keys}}}});
    let hears = |host: Fake, kept: &[&str]| {
        let (client, heard) = (unreached(), Heard::default());
        let reach = reach(&client, &host, &heard);
        let kept: Vec<String> = kept.iter().map(|key| (*key).to_owned()).collect();
        block_on(hears_of(&reach.node, &founded(), &kept))
    };
    let of =
        |people| Fake::answering(&[("identity find", people), ("identity get", account.clone())]);
    let named = |names: &[&str], more: u64| {
        let named = names.iter().map(|name| (*name).to_owned()).collect();
        Some(Hears::People { named, more })
    };
    let five = [(ME, "Me"), (6, "Jun"), (7, "Bora"), (8, "Sol"), (9, "Nari")];
    assert_eq!(
        hears(of(people(5, &five)), &[]),
        named(&["Jun", "Bora", "Sol", "Nari"], 0)
    );
    assert_eq!(
        hears(of(people(8, &five)), &[]),
        named(&["Jun", "Bora", "Sol"], 4)
    );
    let alone = || people(1, &five[..1]);
    assert_eq!(hears(of(alone()), &["0a"]), Some(Hears::OwnDevices));
    assert_eq!(hears(of(alone()), &["0a", "0b"]), None);
    assert_eq!(hears(Fake::default(), &[]), named(&[], 0));
    let older = of(people(5, &five)).before("valset vote");
    assert_eq!(hears(older, &[]), None, "it knows of no end");
}
