//! `Session` polls the node it is on through a status source of its own,
//! on the test clock, and moves only what moved: the poll's misses and
//! answers onto `Chain`; a connect that fails; a switch; leaving.
//!
//! A node taken up for real (`connect_answered`) binds a keyring and
//! notes the node on this device and hands the runtime its roster: the
//! machine's, not a unit test's. The sessions here are seeded on a node
//! already reached (`Session::seed_connected`); the take-up itself is
//! `Account::take_up`'s row in account_tests.rs and the kit's.
use super::silence::{LastReply, Responder};
use super::tests::{
    Heads, a_query_answered, a_query_answered_by, heads, notifies, session, session_of, source,
    status, still,
};
use super::{
    Account, AccountState, AccountStep, ComingIn, KnownState, Link, OPENED_BY, Reach, Screen,
    Session, SessionEvent, SessionState, Silence, Typed,
};
use crate::backend::NodeStatus;
use ducktape_locale::{Phrase, Tongue};
use gpui_kit::{Entity, Subscription, TestAppContext};
use noded_client::words::own;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const ORIGIN: &str = "http://127.0.0.1:1";

const OTHER: &str = "http://127.0.0.1:2";

fn away_with_another_node_at_the_address() -> (Reach, Rc<Cell<usize>>, Rc<Cell<usize>>) {
    let away = |_| {
        Err(noded_client::Error::Unreachable(noded_client::words::own(
            "the node is away",
        )))
    };
    let (followed, asked) = source(away);
    let (at_the_address, answered) = source(|_| Ok(testnet(7)));
    let reach = Reach {
        status: Rc::new(move |_| followed.clone()),
        address: Rc::new(move |_| at_the_address.clone()),
        ..still()
    };
    (reach, asked, answered)
}

#[test]
fn the_address_is_empty_until_this_device_knows_a_node() {
    let first = SessionState::booted(&KnownState::default());
    assert_eq!(first.endpoint, "", "an invite pasted there stands alone");
}

#[tokio::test]
async fn a_typed_address_takes_whoever_answers_there_only_as_it_is_first_asked() {
    let (reach, asked, answered) = away_with_another_node_at_the_address();
    let (_, typed) = Typed::Address(ORIGIN.into()).asked(&reach);
    assert_eq!(typed().await.unwrap().height, 7);
    let later = typed().await;
    assert!(matches!(later, Err(noded_client::Error::Unreachable(_))));
    assert_eq!((asked.get(), answered.get()), (2, 1));
}

#[tokio::test]
async fn access_info_never_takes_another_node_at_its_address() {
    let (reach, asked, answered) = away_with_another_node_at_the_address();
    let (origin, typed) = Typed::Node(ORIGIN.into()).asked(&reach);
    assert_eq!(origin, ORIGIN);
    let missed = typed().await;
    assert!(matches!(missed, Err(noded_client::Error::Unreachable(_))));
    assert_eq!((asked.get(), answered.get()), (1, 0));
}

#[gpui_kit::test]
fn the_address_in_hand_is_asked_again_only_while_its_node_does_not_answer(cx: &mut TestAppContext) {
    let shared =
        cx.update(|cx| super::Shared::for_test(Default::default(), Default::default(), cx));
    let session = &shared.session;
    session.update(cx, |session, cx| {
        session.seed(on_node(), cx);
        assert!(!session.switch_typed(Typed::Address(ORIGIN.into()), cx));
        assert!(!session.get().connecting);
        let away = SessionState {
            link: Link::Away(Silence::Unexplained),
            ..on_node()
        };
        session.seed(away, cx);
        assert!(!session.switch(ORIGIN.into(), cx));
        assert!(session.switch_typed(Typed::Address(ORIGIN.into()), cx));
        assert!(session.get().connecting);
    });
}

/// The access info of a made-up node. Whoever connects by it goes through this device's own reach, which says how far
/// it has come from a thread of its own, at any moment: such a test allows parking.
#[cfg(feature = "reach")]
pub(super) fn access_to(seed: u64) -> node_seal::reach::Pass {
    use commonware_cryptography::{Signer as _, ed25519::PrivateKey};
    use node_seal::reach::{Access, Coordinator, Pass};
    let key = PrivateKey::from_seed(seed);
    let access = Access {
        node: key.public_key().as_ref().try_into().unwrap(),
        chain: "home".into(),
        coordinators: vec![Coordinator {
            key: [7; 32],
            at: "coordinator.example:4433".into(),
        }],
        sequence: 1,
    };
    Pass {
        signed: access.sign(&key),
        invite: Some([5; 32]),
    }
}

#[cfg(feature = "reach")]
fn pasted(pass: &node_seal::reach::Pass) -> String {
    pass.linked()
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn access_info_switches_to_the_node_it_names_and_the_one_in_hand_stays_until_it_answers(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let pass = access_to(1);
    let shared =
        cx.update(|cx| super::Shared::for_test(Default::default(), Default::default(), cx));
    shared.session.update(cx, |session, cx| {
        session.seed(on_node(), cx);
        session.set_endpoint(pasted(&pass), cx);
        let typed = session.typed(cx).expect("access info was refused");
        assert!(session.switch_typed(typed, cx));
        let out = session.get();
        assert!(out.connecting);
        assert!(out.reaching.ends_with(".invalid"), "{}", out.reaching);
        assert_eq!(out.connected_rpc, ORIGIN);
        assert_eq!(out.endpoint, pasted(&pass));
    });
}

fn unanswered() -> super::StatusSource {
    let silent = |_| {
        Err(noded_client::Error::Unreachable(own(
            "error sending request for url",
        )))
    };
    source(silent).0
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn each_attempt_reaches_the_node_from_the_start(cx: &mut TestAppContext) {
    use crate::backend::reach::reaching;
    cx.executor().allow_parking();
    let session = cx.update(session);
    let origin = crate::backend::open_access(access_to(2));
    let attempt = |cx: &mut TestAppContext| {
        session.update(cx, |session, cx| {
            session.known().update(cx, |known, cx| known.reread(cx));
            session.connect_through(origin.clone(), unanswered(), cx)
        });
        cx.run_until_parked();
        reaching(&origin).expect("the node is not reached for")
    };
    let first = attempt(cx);
    let second = attempt(cx);
    assert!(
        !second.same_channel(&first),
        "the second attempt waited on what the first had learned"
    );
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn a_halo_joins_by_the_way_the_app_reaches_the_node_and_waits_while_that_is_being_found(
    cx: &mut TestAppContext,
) {
    use super::Direct;
    use node_seal::reach::Pass;
    let session = cx.update(session);
    let named_by_no_address = crate::backend::open_access(access_to(4));
    let mut joined_by = |url: &str, direct: Option<Direct>| {
        session.update(cx, |session, cx| {
            let reached = SessionState {
                connected_rpc: url.to_owned(),
                direct,
                ..on_node()
            };
            session.seed(reached, cx);
            session.joined_by()
        })
    };
    let by_link = joined_by(&named_by_no_address, Some(Direct::Open));
    let by_link = by_link.and_then(|text| Pass::read(&text).ok());
    assert_eq!(by_link, Some(access_to(4)));
    for unknown in [Some(Direct::Opening), Some(Direct::Absent), None] {
        assert_eq!(joined_by(&named_by_no_address, unknown), None);
    }
    let by_address = Some(ORIGIN.to_owned());
    for told in [Some(Direct::Open), Some(Direct::Absent), None] {
        assert_eq!(joined_by(ORIGIN, told), by_address);
    }
    assert_eq!(joined_by(ORIGIN, Some(Direct::Opening)), None);
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn a_test_that_lets_go_of_its_nodes_leaves_another_tests_reached(cx: &mut TestAppContext) {
    use crate::backend::reach::{reaching, tend};
    let session = cx.update(session);
    let origin = crate::backend::open_access(access_to(3));
    session.update(cx, |session, cx| {
        session.known().update(cx, |known, cx| known.reread(cx));
    });
    std::thread::spawn(|| tend(&[])).join().unwrap();
    assert!(reaching(&origin).is_some(), "another test's end let it go");
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn each_node_of_the_network_in_hand_is_shown_the_word_of_the_key_seated_now(
    cx: &mut TestAppContext,
) {
    use crate::backend::reach::Reaching;
    use commonware_cryptography::{Signer as _, ed25519::PrivateKey};
    use gpui_kit::AppContext as _;
    cx.executor().allow_parking();
    let nodes = [5, 6].map(|node| {
        let url = crate::backend::open_access(access_to(node));
        saved(&url, true, [0; 32]);
        url
    });
    let session = cx.update(session);
    let never_answers = (still().status)(&nodes[0]);
    session.update(cx, |session, cx| {
        session.connect_through(nodes[0].clone(), never_answers, cx);
        session.reach_moves(&Reaching::Seeking, cx);
    });
    cx.run_until_parked();
    let halo = crate::backend::reach::key().unwrap();
    let shown_the_word_of = |key: &str| {
        let held = crate::backend::held_access();
        (held.iter())
            .filter(|held| held.is_vouched_by(key, &halo))
            .count()
    };
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    let (first, seat) = account.read_with(cx, |account, _| {
        (
            account.get().signer_key().to_owned(),
            account.seat().clone(),
        )
    });
    assert_eq!(
        shown_the_word_of(&first),
        nodes.len(),
        "a node that does not answer is shown no word"
    );
    let another: std::sync::Arc<dyn noded_client::Signer> =
        std::sync::Arc::new(PrivateKey::from_seed(9));
    let second = noded_client::hex::hex_encode(&another.public_key());
    cx.background_spawn(async move { seat.seat_key(another).await })
        .detach();
    cx.run_until_parked();
    assert_eq!(
        shown_the_word_of(&second),
        nodes.len(),
        "the word of the key this device left still stands"
    );
    for (url, held) in nodes.iter().zip(crate::backend::held_access()) {
        crate::backend::note_proof(url, held.proof.unwrap(), [9; 32]);
    }
    session.update(cx, |session, cx| {
        session.known().update(cx, |known, cx| known.reread(cx));
    });
    assert_eq!(shown_the_word_of(&second), 0);
    account.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(
        shown_the_word_of(&second),
        nodes.len(),
        "a word for a halo key this device no longer has is still said"
    );
}

#[cfg(feature = "reach")]
const UNADDRESSED: &str = "https://ab.ab.invalid";

#[cfg(feature = "reach")]
fn said(heard: &RefCell<Vec<SessionEvent>>) -> String {
    not_reached(heard).english().to_string()
}

#[cfg(feature = "reach")]
fn not_reached(heard: &RefCell<Vec<SessionEvent>>) -> Phrase {
    match heard.borrow().last() {
        Some(SessionEvent::NotReached { said, .. }) => said.clone(),
        other => panic!("no failure was said: {other:?}"),
    }
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn a_node_with_no_address_not_reached_is_said_as_its_reach_said_and_promised_only_what_goes_on(
    cx: &mut TestAppContext,
) {
    use crate::backend::reach::Reaching;
    use ducktape_reach::Unmet;
    let session = cx.update(session);
    let (heard, _heard) = events(&session, cx);
    let missed = |waits: bool, reach: &Reaching, cx: &mut TestAppContext| {
        session.update(cx, |session, cx| {
            session.connect_through(UNADDRESSED.into(), unanswered(), cx);
            session.waits_for_its_way(waits, cx);
            session.reach_moves(reach, cx);
        });
        cx.run_until_parked();
        said(&heard)
    };
    let promise = "keeps trying while this screen is open";
    let waiting = missed(true, &Reaching::Seeking, cx);
    assert!(waiting.contains(promise), "{waiting}");
    assert!(!waiting.contains("invalid"), "{waiting}");
    let korean = not_reached(&heard).said(Tongue::brought("ko")).to_string();
    assert!(
        korean.starts_with("이 노드에서 아직 응답이 없습니다."),
        "{korean}"
    );
    let passing = missed(false, &Reaching::Seeking, cx);
    assert!(!passing.contains(promise), "{passing}");
    assert!(!passing.contains("invite"), "{passing}");
    let linked = missed(false, &Reaching::Linked, cx);
    assert!(linked.contains("no answer came over the link"), "{linked}");
    assert!(!linked.contains("invite"), "{linked}");
    let unnamed = missed(true, &Reaching::Unmet(Vec::new()), cx);
    assert!(
        unnamed.contains("No server leads to this network"),
        "{unnamed}"
    );
    assert!(!unnamed.contains(promise), "{unnamed}");
    let at = "meet.example:9100".to_owned();
    let shut = |inside: bool| Reaching::Unmet(vec![(at.clone(), Unmet::Undialed { inside })]);
    let inside = missed(true, &shut(true), cx);
    assert!(inside.contains("turn it on in Settings"), "{inside}");
    let outside = missed(true, &shut(false), cx);
    assert!(outside.contains("may not allow one"), "{outside}");
    assert!(!outside.contains("Settings"), "{outside}");
    let turned_down = Reaching::Unmet(vec![
        (at.clone(), Unmet::Undialed { inside: true }),
        ("first.example:9100".into(), Unmet::Declined),
        ("second.example:9100".into(), Unmet::Declined),
    ]);
    let turned_down = missed(true, &turned_down, cx);
    let refusals = turned_down.matches("isn't signed in").count();
    assert_eq!(refusals, 1, "{turned_down}");
    assert!(turned_down.contains("for an invite"), "{turned_down}");
    assert!(!turned_down.contains("introduced"), "{turned_down}");
}

#[cfg(feature = "reach")]
#[test]
fn what_keeps_the_link_shut_is_read_off_the_coordinator_that_came_nearest_the_node() {
    use super::Direct;
    use crate::backend::reach::Reaching;
    use ducktape_reach::{Nowhere, Unmet};
    let of = |steps: &[Unmet]| {
        let at = |step: &Unmet| ("meet.example:9100".to_owned(), *step);
        let steps = steps.iter().map(at).collect();
        Direct::of(&Reaching::Unmet(steps), &Phrase::as_is("home-net"), ORIGIN)
    };
    let failed = |steps: &[Unmet]| match of(steps) {
        Direct::Failed(why) => why.english().to_string(),
        other => panic!("{steps:?} is {other:?}"),
    };
    let outside = Unmet::Undialed { inside: false };
    let inside = Unmet::Undialed { inside: true };
    assert_eq!(of(&[Unmet::Unreached, Unmet::Unlinked]), Direct::Absent);
    assert_eq!(of(&[Unmet::Unlinked, outside]), Direct::Barred);
    let at_home = failed(&[outside, inside]);
    assert!(at_home.contains("Local Network"), "{at_home}");
    assert!(at_home.contains("Ducktape node"), "{at_home}");
    assert!(failed(&[outside, Unmet::Declined]).contains("isn't signed in"));
    assert_eq!(of(&[Unmet::Unreached, Unmet::Unreached]), Direct::Unlisted);
    let direct = |reaching| Direct::of(&reaching, &Phrase::as_is("home-net"), ORIGIN);
    assert_eq!(direct(Reaching::Offline), Direct::Offline);
    assert_eq!(
        direct(Reaching::Nowhere(Nowhere::Unasked)),
        Direct::Unlisted
    );
    assert_eq!(direct(Reaching::Nowhere(Nowhere::Away)), Direct::Absent);
    let one_answered = failed(&[Unmet::Unreached, Unmet::Declined]);
    assert!(one_answered.contains("isn't signed in"));
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn a_networks_name_typed_alone_opens_it_as_its_link_does(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let session = cx.update(session);
    let typed = |text: &str, cx: &mut TestAppContext| {
        session.update(cx, |session, cx| {
            session.set_endpoint(text.to_owned(), cx);
            session.typed(cx)
        })
    };
    let Some(Typed::Node(by_link)) = typed("duck://testnet-0a1b2c3d", cx) else {
        panic!("a network's link was refused");
    };
    let Some(Typed::Node(by_name)) = typed(" Testnet-0A1B2C3D ", cx) else {
        panic!("a network's name was not read as one");
    };
    assert_eq!(by_name, by_link);
    let port = typed("testnet-0a1b2c3d:8545", cx);
    assert!(
        matches!(port, Some(Typed::Address(at)) if at == "http://testnet-0a1b2c3d:8545"),
        "a port makes it an address"
    );

    session.update(cx, |session, cx| {
        session.set_endpoint("testnet-0a1b2c3d".into(), cx);
        session.connect_through(by_name.clone(), unanswered(), cx);
    });
    let reaching = state(&session, cx);
    assert_eq!(reaching.reaching, by_link);
    assert_eq!(
        reaching.endpoint, "testnet-0a1b2c3d",
        "the field keeps the name"
    );
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn a_refused_link_is_said_by_what_the_person_pasted(cx: &mut TestAppContext) {
    use crate::backend::reach::Reaching;
    use ducktape_reach::Unmet;
    use node_seal::reach::Pass;
    cx.executor().allow_parking();
    let session = cx.update(session);
    let (heard, _heard) = events(&session, cx);
    let pastes = |pass: &Pass, cx: &mut TestAppContext| {
        session.update(cx, |session, cx| {
            session.set_endpoint(pasted(pass), cx);
            match session.typed(cx) {
                Some(Typed::Node(origin)) => origin,
                _ => panic!("access info was refused"),
            }
        })
    };
    let refused = |origin: &str, cx: &mut TestAppContext| {
        session.update(cx, |session, cx| {
            session.connect_through(origin.to_owned(), unanswered(), cx);
            session.waits_for_its_way(false, cx);
            let declined = ("meet.example:9100".to_owned(), Unmet::Declined);
            session.reach_moves(&Reaching::Unmet(vec![declined]), cx);
        });
        cx.run_until_parked();
        said(&heard)
    };
    let signed_out = "This computer isn't signed in to this network. To get in, ask";
    let of_invite = "That invite didn't let this computer in. An invite that was";
    let invite = access_to(8);
    let plain = Pass {
        invite: None,
        ..invite.clone()
    };

    let origin = pastes(&invite, cx);
    let why = refused(&origin, cx);
    assert!(why.starts_with(of_invite), "{why}");

    assert_eq!(pastes(&plain, cx), origin);
    let mut held = crate::backend::held_access().into_iter();
    let held = held.find(|held| held.url == origin).unwrap();
    assert!(
        held.pass.invite.is_some(),
        "the invite stays beside the link"
    );
    let why = refused(&origin, cx);
    assert!(why.starts_with(signed_out), "{why}");
    assert!(!why.contains("used"), "{why}");
    assert!(!why.contains("withdrawn"), "{why}");

    pastes(&invite, cx);
    crate::backend::spend_invite(&origin);
    let why = refused(&origin, cx);
    assert!(why.starts_with(signed_out), "{why}");

    let known = crate::backend::open_access(access_to(9));
    let why = refused(&known, cx);
    assert!(why.starts_with(signed_out), "{why}");
    let korean = not_reached(&heard).said(Tongue::brought("ko")).to_string();
    let signed_out = "이 컴퓨터에서는 이 네트워크에 로그인되어 있지 않습니다.";
    assert!(korean.starts_with(signed_out), "{korean}");

    pastes(&access_to(9), cx);
    refused(&known, cx);
    let korean = not_reached(&heard).said(Tongue::brought("ko")).to_string();
    let of_invite = "이 초대장으로는 이 컴퓨터에서 들어갈 수 없습니다.";
    assert!(korean.starts_with(of_invite), "{korean}");
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn a_nodes_door_is_heard_as_its_link_opens_and_kept_while_it_is_gone(cx: &mut TestAppContext) {
    use super::Direct;
    use crate::backend::reach::Reaching;
    use crate::backend::{HeardDoor, RecentEndpoint};
    use ducktape_reach::Unmet;
    use futures::FutureExt as _;
    use noded_client::wire::{HaloDoor, OnRouter};
    let session = cx.update(session);
    let asked = Rc::new(Cell::new(0));
    let count = asked.clone();
    let door = move || {
        count.set(count.get() + 1);
        let opened = OnRouter::Open {
            port: 40_000 + count.get(),
        };
        let door = HaloDoor {
            port: 50_060,
            router: abi::open::Open::of(&opened),
            kept_from_beside: abi::open::Later(false),
        };
        async move { Ok(Some(door)) }.boxed_local()
    };
    let node = RecentEndpoint {
        url: UNADDRESSED.into(),
        network: "session-test".into(),
        genesis: Some([4; 32]),
        ..Default::default()
    };
    let in_hand = SessionState {
        connected_rpc: UNADDRESSED.into(),
        ..on_node()
    };
    session.update(cx, |session, cx| {
        session.door_through(door);
        (session.known()).update(cx, |known, cx| known.note(node, None, cx));
        session.seed(in_hand, cx);
    });
    let moves = |now: Reaching, cx: &mut TestAppContext| {
        session.update(cx, |session, cx| session.direct_moved(&now, cx));
        cx.run_until_parked();
    };
    let kept = |cx: &mut TestAppContext| {
        let known = session.read_with(cx, |session, _| session.known());
        let door = known.read_with(cx, |known, _| {
            known.get().door(UNADDRESSED).and_then(HeardDoor::read)
        });
        door.map(|door| door.router)
    };
    moves(Reaching::Seeking, cx);
    assert_eq!((asked.get(), kept(cx)), (0, None));
    moves(Reaching::Linked, cx);
    moves(Reaching::Linked, cx);
    let first = Some(OnRouter::Open { port: 40_001 });
    assert_eq!((asked.get(), kept(cx)), (1, first.clone()));
    let gone = vec![("meet.example:9100".to_owned(), Unmet::Unlinked)];
    moves(Reaching::Unmet(gone), cx);
    assert_eq!(state(&session, cx).direct, Some(Direct::Absent));
    assert_eq!((asked.get(), kept(cx)), (1, first));
    moves(Reaching::Linked, cx);
    let second = Some(OnRouter::Open { port: 40_002 });
    assert_eq!((asked.get(), kept(cx)), (2, second));
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn an_attempt_kept_from_the_local_network_goes_on_by_itself_once_its_way_opens(
    cx: &mut TestAppContext,
) {
    use crate::backend::reach::Reaching;
    use ducktape_reach::Unmet;
    let session = cx.update(session);
    let (silent, asked) = source(|_| Err(noded_client::Error::Unreachable(own("no way opened"))));
    let shut = Reaching::Unmet(vec![(
        "meet.example:9100".into(),
        Unmet::Undialed { inside: true },
    )]);
    session.update(cx, |session, cx| {
        session.connect_through(UNADDRESSED.into(), silent, cx);
        session.reach_moves(&Reaching::Seeking, cx);
    });
    cx.run_until_parked();
    session.update(cx, |session, cx| session.reach_moves(&shut, cx));
    let said = state(&session, cx).unreached;
    assert!(said.english().contains("Local Network"));
    assert_eq!(asked.get(), 1);
    session.update(cx, |session, cx| session.reach_moves(&Reaching::Linked, cx));
    cx.run_until_parked();
    assert_eq!(
        asked.get(),
        2,
        "the way opened and nothing was asked over it"
    );
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn a_way_that_opens_while_the_request_is_out_is_asked_over_once_and_nothing_is_said_before(
    cx: &mut TestAppContext,
) {
    use crate::backend::reach::Reaching;
    let session = cx.update(session);
    let (heard, _heard) = events(&session, cx);
    let (silent, asked) = source(|_| Err(noded_client::Error::Unreachable(own("no way opened"))));
    session.update(cx, |session, cx| {
        session.connect_through(UNADDRESSED.into(), silent, cx);
        session.reach_moves(&Reaching::Linked, cx);
    });
    cx.run_until_parked();
    assert_eq!(asked.get(), 2, "the way that opened was lost");
    let failures = |event: &&SessionEvent| matches!(event, SessionEvent::NotReached { .. });
    let said = heard.borrow().iter().filter(failures).count();
    assert_eq!(said, 1, "{:?}", heard.borrow());
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn an_attempt_ends_whole_once_it_answers_or_its_screen_or_its_text_goes(cx: &mut TestAppContext) {
    use crate::backend::reach::Reaching;
    use ducktape_reach::Unmet;
    let session = cx.update(session);
    let shut = Reaching::Unmet(vec![("meet.example:9100".into(), Unmet::Unreached)]);
    let ended = |end: &dyn Fn(&mut Session, &mut gpui_kit::Context<Session>),
                 cx: &mut TestAppContext| {
        let (silent, asked) =
            source(|_| Err(noded_client::Error::Unreachable(own("no way opened"))));
        session.update(cx, |session, cx| {
            session.connect_through(UNADDRESSED.into(), silent, cx);
            session.reach_moves(&shut, cx);
        });
        cx.run_until_parked();
        assert!(!state(&session, cx).unreached.is_empty());
        session.update(cx, |session, cx| {
            end(session, cx);
            assert!(session.get().unreached.is_empty());
            session.reach_moves(&Reaching::Linked, cx);
        });
        cx.run_until_parked();
        assert_eq!(asked.get(), 1, "an attempt that ended was taken up");
    };
    ended(
        &|session, cx| session.set_endpoint("elsewhere.example".into(), cx),
        cx,
    );
    ended(&|session, cx| session.waits_for_its_way(false, cx), cx);
    ended(&|session, cx| session.disconnect(cx), cx);
    session.update(cx, |session, cx| {
        session.connect_through(ORIGIN.into(), source(|_| Ok(testnet(7))).0, cx);
        session.reach_moves(&shut, cx);
    });
    cx.run_until_parked();
    let answered = state(&session, cx);
    assert!(answered.connected);
    assert!(
        answered.unreached.is_empty(),
        "a node that answered was said unreached"
    );
}

fn testnet(height: u64) -> NodeStatus {
    NodeStatus {
        network: "session-test".into(),
        ..status(height)
    }
}

fn events(
    session: &Entity<Session>,
    cx: &mut TestAppContext,
) -> (Rc<RefCell<Vec<SessionEvent>>>, Subscription) {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let keep = heard.clone();
    let observing = cx.update(|cx| {
        cx.subscribe(session, move |_, event: &SessionEvent, _| {
            keep.borrow_mut().push(event.clone())
        })
    });
    (heard, observing)
}

fn chain(session: &Entity<Session>, cx: &mut TestAppContext) -> Entity<super::Chain> {
    session.read_with(cx, |session, _| session.parts().0)
}

fn screen(session: &Entity<Session>, cx: &mut TestAppContext) -> Screen {
    let (_, _, screen) = session.read_with(cx, |session, _| session.parts());
    screen.read_with(cx, |screen, _| *screen.get())
}

fn state(session: &Entity<Session>, cx: &mut TestAppContext) -> SessionState {
    session.read_with(cx, |session, _| session.get().clone())
}

fn on_node() -> SessionState {
    SessionState {
        connected: true,
        connected_rpc: ORIGIN.into(),
        endpoint: ORIGIN.into(),
        network: "session-test".into(),
        chain: "session-test".into(),
        ..SessionState::booted(&KnownState::load())
    }
}

fn following(
    answer: impl Fn(usize) -> Result<NodeStatus, noded_client::Error> + 'static,
    cx: &mut TestAppContext,
) -> (Entity<Session>, Rc<Cell<usize>>, Heads) {
    let session = cx.update(session);
    let (source, asked) = source(answer);
    let (fed, heads) = heads();
    session.update(cx, |session, cx| {
        session.heads_through(fed);
        session.seed_connected(on_node(), source, cx);
    });
    cx.run_until_parked();
    (session, asked, heads)
}

fn last_reply(session: &Entity<Session>, cx: &mut TestAppContext) -> Option<LastReply> {
    match state(session, cx).link {
        Link::Away(Silence::Unanswered(last)) => Some(last),
        _ => None,
    }
}

fn height(session: &Entity<Session>, cx: &mut TestAppContext) -> i64 {
    chain(session, cx).read_with(cx, |chain, _| chain.height)
}

#[gpui_kit::test]
fn a_node_not_reached_is_said_and_a_new_try_clears_it(cx: &mut TestAppContext) {
    let session = cx.update(session);
    let (source, asked) = source(|_| {
        Err(noded_client::Error::Unreachable(noded_client::words::own(
            "error sending request for url",
        )))
    });
    session.update(cx, |session, cx| {
        session.connect_through(ORIGIN.into(), source, cx)
    });
    assert!(state(&session, cx).connecting);
    cx.run_until_parked();
    let failed = state(&session, cx);
    assert!(!failed.connected && !failed.connecting);
    assert_eq!(asked.get(), 1);
    assert_eq!(
        failed.error.english(),
        "Nothing answered at 127.0.0.1:1. Check the address, and that the node is up and \
         reachable from this computer's network."
    );
    session.update(cx, |session, cx| {
        session.set_endpoint("not a url at all".into(), cx)
    });
    assert!(state(&session, cx).error.is_empty());
    session.update(cx, |session, cx| session.submit(cx));
    let refused = state(&session, cx);
    assert_eq!(refused.endpoint_error, OPENED_BY.unread);
    assert!(!refused.connecting, "a refused address was tried");
}

#[gpui_kit::test]
fn connect_with_nothing_typed_asks_for_the_link(cx: &mut TestAppContext) {
    let session = cx.update(session);
    for nothing in ["", "  "] {
        session.update(cx, |session, cx| {
            session.set_endpoint(nothing.into(), cx);
            session.submit(cx)
        });
        let asked = state(&session, cx);
        assert_eq!(asked.endpoint_error, OPENED_BY.missing);
        assert!(!asked.connecting, "nothing was tried");
    }
}

#[gpui_kit::test]
fn a_connect_out_reaches_for_the_address_it_was_started_with(cx: &mut TestAppContext) {
    let session = cx.update(session);
    let (source, _) = source(|_| {
        Err(noded_client::Error::Unreachable(noded_client::words::own(
            "error sending request for url",
        )))
    });
    session.update(cx, |session, cx| {
        session.connect_through(ORIGIN.into(), source, cx)
    });
    assert_eq!(state(&session, cx).reaching, ORIGIN);
    let typed = format!("{ORIGIN}9");
    session.update(cx, |session, cx| session.set_endpoint(typed.clone(), cx));
    let out = state(&session, cx);
    assert!(out.connecting);
    assert_eq!(out.endpoint, typed);
    assert_eq!(out.reaching, ORIGIN, "the attempt out followed the typing");
    cx.run_until_parked();
    let failed = state(&session, cx);
    assert!(failed.reaching.is_empty(), "no attempt is out");
    let error = failed.error.said(Tongue::brought("ko"));
    assert!(
        error.contains("127.0.0.1:1") && !error.contains("127.0.0.1:19"),
        "the failure named an address that was not tried: {error}"
    );
}

#[gpui_kit::test]
fn an_unchanged_head_notifies_nothing(cx: &mut TestAppContext) {
    let (session, asked, heads) = following(|_| Ok(testnet(7)), cx);
    heads.send(7);
    cx.run_until_parked();
    let chain = chain(&session, cx);
    let (sessions, _a) = notifies(&session, cx);
    let (chains, _b) = notifies(&chain, cx);
    heads.send(7);
    heads.send(7);
    cx.run_until_parked();
    assert_eq!(sessions.get(), 0, "a still chain moved the session");
    assert_eq!(chains.get(), 0, "a still chain moved the chain");
    assert_eq!(asked.get(), 0, "a head asked a status");
}

#[gpui_kit::test]
fn a_moved_height_notifies_the_chain_and_not_the_session(cx: &mut TestAppContext) {
    let (session, _, heads) = following(|_| Ok(testnet(7)), cx);
    heads.send(7);
    cx.run_until_parked();
    let chain = chain(&session, cx);
    assert_eq!(chain.read_with(cx, |chain, _| chain.height), 7);
    let (sessions, _a) = notifies(&session, cx);
    let (chains, _b) = notifies(&chain, cx);
    heads.send(8);
    cx.run_until_parked();
    assert_eq!(chain.read_with(cx, |chain, _| chain.height), 8);
    assert_eq!(chains.get(), 1, "a block did not move the chain once");
    assert_eq!(sessions.get(), 0, "a block moved the session");
}

#[gpui_kit::test]
fn heard_moves_without_a_notify(cx: &mut TestAppContext) {
    let (session, _, heads) = following(|_| Ok(testnet(7)), cx);
    heads.send(7);
    cx.run_until_parked();
    let chain = chain(&session, cx);
    chain.update(cx, |chain, _| chain.heard = 0);
    let (chains, _b) = notifies(&chain, cx);
    let before = crate::runtime::notify::wall();
    heads.send(7);
    cx.run_until_parked();
    let heard = chain.read_with(cx, |chain, _| chain.heard);
    assert!(
        heard >= before,
        "heard is the wall clock: {heard} < {before}"
    );
    assert_eq!(
        chains.get(),
        0,
        "a head that only moved heard notified the chain"
    );
}

#[gpui_kit::test]
fn a_lost_node_reads_answering_at_its_next_head_which_asks_its_status(cx: &mut TestAppContext) {
    let (session, asked, heads) = following(|_| Ok(testnet(7)), cx);
    heads.send(7);
    cx.run_until_parked();
    heads.lose();
    cx.run_until_parked();
    let lost = state(&session, cx);
    assert_eq!(
        lost.link,
        Link::Away(Silence::Unexplained),
        "a lost socket read other than reconnecting"
    );
    assert!(lost.connected, "a lost node is still the node in hand");
    assert_eq!(asked.get(), 0, "the loss asked a status");
    heads.lose();
    cx.run_until_parked();
    let heard = chain(&session, cx).read_with(cx, |chain, _| chain.heard);
    let last = last_reply(&session, cx).expect("asked again, it did not answer");
    let by = Responder::Network;
    assert_eq!(last, LastReply { at: heard, by });
    heads.send(8);
    cx.run_until_parked();
    assert!(
        state(&session, cx).link == Link::Connected,
        "a head did not read the node back"
    );
    assert_eq!(asked.get(), 1, "the head after a loss asked no status");
    assert_eq!(heads.opens(), 1, "a loss its source heals opened it again");
}

#[gpui_kit::test]
fn a_silent_computer_is_named_where_it_alone_keeps_the_network_and_answered_last(
    cx: &mut TestAppContext,
) {
    let answers = NodeStatus {
        identity: vec![1; 32],
        ..testnet(7)
    };
    let (session, _, heads) = following(move |_| Ok(answers.clone()), cx);
    let mut by = |key: u8, name: Option<&str>| {
        session.update(cx, |session, cx| session.ask_status(cx));
        cx.run_until_parked();
        session.update(cx, |session, _| session.only_member_is(vec![key; 32], name));
        for _ in 0..2 {
            heads.lose();
            cx.run_until_parked();
        }
        let last = last_reply(&session, cx).expect("nothing says who fell silent");
        heads.send(8);
        cx.run_until_parked();
        last.by
    };
    let press = || Some("press".to_owned());
    assert_eq!(by(1, Some("press")), Responder::Computer(press()));
    assert_eq!(by(1, None), Responder::Computer(None));
    assert_eq!(by(2, Some("press")), Responder::Network, "another answered");
}

#[gpui_kit::test]
fn a_switch_that_does_not_land_keeps_the_network_in_hand(cx: &mut TestAppContext) {
    let (session, _, heads) = following(|_| Ok(testnet(7)), cx);
    let (heard, _heard) = events(&session, cx);
    let (other, _) = source(|_| {
        Err(noded_client::Error::Unreachable(noded_client::words::own(
            "error sending request",
        )))
    });
    session.update(cx, |session, cx| {
        session.connect_through(OTHER.into(), other, cx)
    });
    let reaching = state(&session, cx);
    assert!(reaching.connected && reaching.connecting);
    assert_eq!(reaching.endpoint, OTHER);
    cx.run_until_parked();
    let kept = state(&session, cx);
    assert!(kept.connected && !kept.connecting);
    assert_eq!(kept.connected_rpc, ORIGIN);
    assert_eq!(
        kept.endpoint, ORIGIN,
        "the address went back to the node in hand"
    );
    assert!(
        kept.error.is_empty(),
        "a failed switch was said under the field"
    );
    assert!(
        matches!(
            &heard.borrow()[..],
            [SessionEvent::Reaching, SessionEvent::NotReached { origin, said }] if origin == OTHER && said.english().contains("127.0.0.1:2.")
        ),
        "{:?}",
        heard.borrow()
    );
    heads.send(9);
    cx.run_until_parked();
    assert_eq!(height(&session, cx), 9, "the heads stopped");
    session.update(cx, |session, cx| session.switch(ORIGIN.into(), cx));
    assert!(!state(&session, cx).connecting);
}

#[gpui_kit::test]
fn switching_back_supersedes_an_unanswered_connection(cx: &mut TestAppContext) {
    let shared =
        cx.update(|cx| super::Shared::for_test(Default::default(), Default::default(), cx));
    let session = &shared.session;
    session.update(cx, |session, cx| session.seed(on_node(), cx));
    session.update(cx, |session, cx| session.switch(ORIGIN.into(), cx));
    assert!(!state(session, cx).connecting);

    let (reply, receive) = futures::channel::oneshot::channel();
    let once = RefCell::new(Some(receive));
    let source: super::StatusSource = Rc::new(move || {
        let receive = once.borrow_mut().take().unwrap();
        Box::pin(async move { Ok(receive.await.unwrap()) })
    });
    session.update(cx, |session, cx| {
        session.connect_through(OTHER.into(), source, cx)
    });
    cx.run_until_parked();
    assert_eq!(state(session, cx).reaching, OTHER);
    assert!(!reply.is_canceled());
    session.update(cx, |session, cx| session.switch(ORIGIN.into(), cx));
    cx.run_until_parked();
    assert!(reply.send(testnet(7)).is_err());
    cx.run_until_parked();
    let kept = state(session, cx);
    assert!(kept.connecting);
    assert_eq!(kept.reaching, ORIGIN);
    assert_eq!(kept.connected_rpc, ORIGIN);
}

#[gpui_kit::test]
fn disconnecting_leaves_everything_of_the_network(cx: &mut TestAppContext) {
    let (session, _, heads) = following(|_| Ok(testnet(7)), cx);
    let (chain, account, _) = session.read_with(cx, |session, _| session.parts());
    account.update(cx, |account, cx| {
        let mut signed_in = account.get().clone();
        signed_in.key = crate::backend::KeySeat::Open("ab".into());
        signed_in.error = Phrase::as_is("wrong");
        account.seed(signed_in, None, None, cx);
    });
    let (heard, _heard) = events(&session, cx);
    session.update(cx, |session, cx| session.disconnect(cx));
    cx.run_until_parked();
    let left = state(&session, cx);
    assert!(!left.connected && left.network.is_empty() && left.chain.is_empty());
    assert_eq!(*heard.borrow(), [SessionEvent::LeftNetwork]);
    assert_eq!(chain.read_with(cx, |chain, _| chain.node.clone()), None);
    assert_eq!(screen(&session, cx), Screen::Connect);
    let account = account.read_with(cx, |account, _| account.get().clone());
    assert!(account.signer_key().is_empty() && account.error.is_empty());
    heads.send(9);
    cx.run_until_parked();
    assert_ne!(
        height(&session, cx),
        9,
        "the heads were followed after leaving"
    );
}

#[gpui_kit::test]
fn a_network_is_said_left_as_it_is_let_go_and_never_as_one_is_reached(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const NODE: &str = "http://127.0.0.1:21";
    let session = cx.update(session);
    let (heard, _heard) = events(&session, cx);
    let reach = |cx: &mut TestAppContext| {
        let (answers, _) = source(|_| Ok(status(7)));
        session.update(cx, |session, cx| {
            session.connect_through(NODE.into(), answers, cx)
        });
        cx.run_until_parked();
        assert!(state(&session, cx).connected);
        heard.take()
    };
    let reached = [
        SessionEvent::Reaching,
        SessionEvent::Connected {
            origin: NODE.into(),
        },
    ];
    session.update(cx, |session, cx| {
        session.connect_through(NODE.into(), unanswered(), cx);
        session.disconnect(cx)
    });
    cx.run_until_parked();
    assert_eq!(heard.take(), [SessionEvent::Reaching], "a reach given up");
    assert_eq!(reach(cx), reached, "the first network reached");
    session.update(cx, |session, cx| session.disconnect(cx));
    cx.run_until_parked();
    assert_eq!(heard.take(), [SessionEvent::LeftNetwork]);
    assert_eq!(reach(cx), reached, "a network reached after one was left");
}

const ELSEWHERE: &str = "http://127.0.0.1:3";

fn knowing_two_networks(cx: &mut TestAppContext) -> Entity<Session> {
    let session = cx.update(session);
    let known = session.read_with(cx, |session, _| session.known());
    let node = |url: &str, network: &str, genesis| crate::backend::RecentEndpoint {
        url: url.into(),
        network: network.into(),
        genesis: Some([genesis; 32]),
        ..Default::default()
    };
    known.update(cx, |known, cx| {
        for node in [
            node(ELSEWHERE, "elsewhere", 2),
            node(OTHER, "session-test", 1),
            node(ORIGIN, "session-test", 1),
        ] {
            known.note(node, None, cx);
        }
    });
    session.update(cx, |session, cx| session.seed(on_node(), cx));
    session
}

fn known_nodes(session: &Entity<Session>, cx: &mut TestAppContext) -> Vec<String> {
    let known = session.read_with(cx, |session, _| session.known());
    let recent = known.read_with(cx, |known, _| known.get().recent());
    recent.into_iter().map(|node| node.url).collect()
}

#[gpui_kit::test]
fn forgetting_the_network_in_hand_leaves_it_and_takes_every_node_of_it(cx: &mut TestAppContext) {
    let session = knowing_two_networks(cx);
    session.update(cx, |session, cx| session.forget_network(OTHER, cx));
    cx.run_until_parked();
    assert_eq!(known_nodes(&session, cx), [ELSEWHERE]);
    let left = state(&session, cx);
    assert!(!left.connected && left.connected_rpc.is_empty());
    assert_eq!(screen(&session, cx), Screen::Connect);
}

fn forgotten_while_it_is_reached_for(
    meanwhile: fn(&mut Session, &mut gpui_kit::Context<Session>),
    cx: &mut TestAppContext,
) {
    let session = knowing_two_networks(cx);
    let (reply, receive) = futures::channel::oneshot::channel();
    let once = RefCell::new(Some(receive));
    let source: super::StatusSource = Rc::new(move || {
        let receive = once.borrow_mut().take().unwrap();
        Box::pin(async move { Ok(receive.await.unwrap()) })
    });
    session.update(cx, |session, cx| {
        session.connect_through(ELSEWHERE.into(), source, cx);
        meanwhile(session, cx);
    });
    cx.run_until_parked();
    assert_eq!(state(&session, cx).reaching, ELSEWHERE);
    session.update(cx, |session, cx| session.forget_network(ELSEWHERE, cx));
    cx.run_until_parked();
    let _ = reply.send(testnet(7));
    cx.run_until_parked();
    assert_eq!(known_nodes(&session, cx), [ORIGIN, OTHER]);
    let kept = state(&session, cx);
    assert!(kept.connected && !kept.connecting && kept.reaching.is_empty());
    assert_eq!(
        (kept.connected_rpc.as_str(), kept.endpoint.as_str()),
        (ORIGIN, ORIGIN)
    );
}

#[gpui_kit::test]
fn a_network_forgotten_while_it_is_reached_for_does_not_come_back(cx: &mut TestAppContext) {
    forgotten_while_it_is_reached_for(|_, _| {}, cx);
}

#[gpui_kit::test]
fn a_network_forgotten_once_another_address_is_typed_over_its_attempt_does_not_come_back(
    cx: &mut TestAppContext,
) {
    forgotten_while_it_is_reached_for(|session, cx| session.set_endpoint(String::new(), cx), cx);
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn a_node_forgotten_while_its_attempt_waits_for_a_way_is_not_asked_once_it_opens(
    cx: &mut TestAppContext,
) {
    use crate::backend::reach::Reaching;
    let session = knowing_two_networks(cx);
    let (silent, asked) = source(|_| Err(noded_client::Error::Unreachable(own("no way opened"))));
    session.update(cx, |session, cx| {
        session.connect_through(ELSEWHERE.into(), silent, cx);
        session.waits_for_its_way(true, cx);
        session.reach_moves(&Reaching::Seeking, cx);
    });
    cx.run_until_parked();
    assert!(!state(&session, cx).connecting);
    session.update(cx, |session, cx| {
        session.forget(ELSEWHERE, cx);
        session.reach_moves(&Reaching::Linked, cx);
    });
    cx.run_until_parked();
    assert_eq!(asked.get(), 1);
    assert_eq!(known_nodes(&session, cx), [ORIGIN, OTHER]);
}

#[gpui_kit::test]
fn a_deleted_account_leaves_its_network_and_says_so(cx: &mut TestAppContext) {
    let (session, _, _heads) = following(|_| Ok(testnet(7)), cx);
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    let said = Rc::new(RefCell::new(Vec::new()));
    let keep = said.clone();
    let _said = cx.update(|cx| {
        cx.subscribe(&account, move |_, event: &super::AccountEvent, _| {
            keep.borrow_mut().push(event.clone())
        })
    });
    account.update(cx, |account, cx| {
        let mut signed_in = account.get().clone();
        signed_in.key = crate::backend::KeySeat::Open("ab".into());
        signed_in.account = Some(Some((4, "mina".into())));
        account.seed(signed_in, None, None, cx);
        account.deleted(ORIGIN, cx);
    });
    cx.run_until_parked();
    assert_eq!(screen(&session, cx), Screen::Connect);
    assert!(!state(&session, cx).connected);
    let left = account.read_with(cx, |account, _| account.get().clone());
    assert!(left.signer_key().is_empty() && left.account.is_none());
    let said = said.borrow();
    assert!(
        matches!(&said[..], [super::AccountEvent::Done(words), super::AccountEvent::Deleted] if words.english().as_str().contains("deleted")),
        "{said:?}"
    );
}

#[gpui_kit::test]
fn session_methods_record_under_reducer_connect(cx: &mut TestAppContext) {
    let _on = crate::perf::on_for_test();
    let (session, _, _heads) = following(|_| Ok(testnet(7)), cx);
    session.update(cx, |session, cx| session.poll_now(cx));
    cx.run_until_parked();
    let snapshot = crate::perf::snapshot(false);
    assert!(
        snapshot["shell"]["reducer.connect"].is_object(),
        "no reducer.connect timer: {}",
        snapshot["shell"]
    );
}

#[gpui_kit::test]
fn the_heads_stop_in_the_background_and_the_status_is_asked_in_front(cx: &mut TestAppContext) {
    use gpui_kit::AppLifecyclePhase::{Background, Foreground};
    let (session, asked, heads) = following(|n| Ok(testnet(n as u64 + 1)), cx);
    session.update(cx, |session, cx| session.lifecycle(Background, cx));
    heads.send(5);
    cx.run_until_parked();
    assert_eq!(
        height(&session, cx),
        -1,
        "a head was heard in the background"
    );
    assert_eq!(asked.get(), 0, "the node was asked in the background");
    session.update(cx, |session, cx| session.lifecycle(Foreground, cx));
    cx.run_until_parked();
    assert_eq!(asked.get(), 1, "coming to the front did not ask at once");
    assert_eq!(heads.opens(), 2, "the heads socket did not open again");
    heads.send(9);
    cx.run_until_parked();
    assert_eq!(height(&session, cx), 9);
}

#[gpui_kit::test]
async fn an_app_behind_another_keeps_no_connection_to_its_node(cx: &mut TestAppContext) {
    use super::slice::on_runtime;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    cx.executor().allow_parking();
    let node = on_runtime(tokio::net::TcpListener::bind("127.0.0.1:0"));
    let node = node.await.unwrap();
    let client = crate::backend::rpc_client(format!("http://{}", node.local_addr().unwrap()));
    let answers = async {
        let (mut kept, _) = node.accept().await.unwrap();
        let _ = kept.read(&mut [0; 4096]).await.unwrap();
        let none = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
        kept.write_all(none).await.unwrap();
        kept
    };
    let asked = futures::future::join(client.capabilities(), answers);
    let (answer, mut kept) = on_runtime(asked).await;
    assert!(answer.is_ok(), "{answer:?}");
    let (session, _, _heads) = following(|_| Ok(testnet(7)), cx);
    session.update(cx, |session, cx| {
        session.watching_with(client, watched);
        session.lifecycle(gpui_kit::AppLifecyclePhase::Background, cx);
    });
    let ended = on_runtime(kept.read(&mut [0; 1])).await;
    assert!(matches!(ended, Ok(0) | Err(_)), "{ended:?}");
}

#[gpui_kit::test]
async fn a_computer_that_slept_follows_its_node_over_a_connection_opened_since(
    cx: &mut TestAppContext,
) {
    use super::slice::on_runtime;
    use futures::StreamExt as _;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    cx.executor().allow_parking();
    let node = on_runtime(tokio::net::TcpListener::bind("127.0.0.1:0"));
    let node = node.await.unwrap();
    let client = crate::backend::rpc_client(format!("http://{}", node.local_addr().unwrap()));
    let says_nothing_more = async {
        let (mut asked, _) = node.accept().await.unwrap();
        let _ = asked.read(&mut [0; 4096]).await.unwrap();
        let none = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        asked.write_all(none).await.unwrap();
        let (followed, _) = node.accept().await.unwrap();
        tokio_tungstenite::accept_async(followed).await.unwrap()
    };
    client.heard_capabilities(Default::default());
    let followed = futures::future::join(client.heads_kept(), says_nothing_more);
    let (heads, _stands) = on_runtime(followed).await;
    let mut heads = heads.unwrap();
    let (session, _, _heads) = following(|_| Ok(testnet(7)), cx);
    session.update(cx, |session, _| {
        session.watching_with(client, watched);
        session.computer_woke();
    });
    let ended = on_runtime(heads.next()).await;
    assert!(!matches!(ended, Some(Ok(_))), "it is followed as before");
}

fn on_its_runtime_last_heard(
    seconds_ago: i64,
    cx: &mut TestAppContext,
) -> (
    Entity<Session>,
    Heads,
    std::sync::Arc<crate::runtime::Network>,
) {
    let (session, _, heads) = following(|_| Ok(testnet(7)), cx);
    session.update(cx, |session, _| session.on_its_runtime());
    heads.send(7);
    cx.run_until_parked();
    let last_heard = crate::runtime::notify::wall() - seconds_ago;
    chain(&session, cx).update(cx, |chain, _| chain.heard = last_heard);
    let network = session.read_with(cx, |session, _| session.network().clone());
    (session, heads, network)
}

#[gpui_kit::test]
fn a_node_heard_after_a_minute_of_silence_has_the_views_start_over_once(cx: &mut TestAppContext) {
    for (seconds_ago, starts_over) in [(61, 1), (5, 0)] {
        let (_session, heads, network) = on_its_runtime_last_heard(seconds_ago, cx);
        heads.lose();
        cx.run_until_parked();
        let before = network.checked();
        heads.lose();
        cx.run_until_parked();
        assert_eq!(network.checked(), before, "nothing starts over while lost");
        heads.send(7);
        cx.run_until_parked();
        assert_eq!(network.checked() - before, starts_over, "{seconds_ago} s");
        heads.send(7);
        cx.run_until_parked();
        assert_eq!(
            network.checked() - before,
            starts_over,
            "{seconds_ago} s, again"
        );
    }
}

#[gpui_kit::test]
fn an_app_behind_for_a_minute_has_the_views_start_over_as_its_node_is_heard(
    cx: &mut TestAppContext,
) {
    use gpui_kit::AppLifecyclePhase::{Background, Foreground};
    for (seconds_ago, starts_over) in [(61, 1), (5, 0)] {
        let (session, heads, network) = on_its_runtime_last_heard(seconds_ago, cx);
        session.update(cx, |session, cx| session.lifecycle(Background, cx));
        session.update(cx, |session, cx| session.lifecycle(Foreground, cx));
        cx.run_until_parked();
        let before = network.checked();
        heads.send(7);
        cx.run_until_parked();
        assert_eq!(network.checked() - before, starts_over, "{seconds_ago} s");
    }
}

#[gpui_kit::test]
fn a_network_left_and_joined_again_starts_no_view_over(cx: &mut TestAppContext) {
    let (session, heads, network) = on_its_runtime_last_heard(61, cx);
    heads.lose();
    cx.run_until_parked();
    session.update(cx, |session, cx| session.disconnect(cx));
    let before = network.checked();
    let (source, _) = source(|_| Ok(testnet(7)));
    session.update(cx, |session, cx| {
        session.seed_connected(on_node(), source, cx)
    });
    cx.run_until_parked();
    heads.send(7);
    cx.run_until_parked();
    assert_eq!(network.checked(), before);
}

fn saved(url: &str, signed_in: bool, genesis: [u8; 32]) {
    crate::backend::note_endpoint(
        crate::backend::RecentEndpoint {
            url: url.into(),
            network: "testkit".into(),
            genesis: Some(genesis),
            signed_in,
            ..Default::default()
        },
        None,
    );
}

fn on_desk(screen: Screen) -> bool {
    matches!(screen, Screen::Desk | Screen::Layout)
}

#[gpui_kit::test]
fn a_saved_network_lands_on_the_desk_before_its_node_answers(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:11";
    saved(SAVED, true, [0; 32]);
    let session = cx.update(session);
    let (source, _) = source(|n| Ok(status(7 + n as u64)));
    let (fed, heads) = heads();
    session.update(cx, |session, cx| {
        session.heads_through(fed);
        session.connect_through(SAVED.into(), source, cx)
    });
    let presumed = state(&session, cx);
    assert!(presumed.connected && presumed.connecting, "{presumed:?}");
    assert_eq!(presumed.link, Link::Unheard, "nothing answered yet");
    assert_eq!(
        presumed.chain,
        crate::runtime::chain_named("testkit", &[0; 32])
    );
    let shown = screen(&session, cx);
    assert!(
        on_desk(shown),
        "a saved network waited for its node: {shown:?}"
    );
    cx.run_until_parked();
    let confirmed = state(&session, cx);
    assert!(confirmed.connected && !confirmed.connecting && confirmed.link == Link::Connected);
    assert_eq!(
        chain(&session, cx).read_with(cx, |chain, _| chain.height),
        7
    );
    assert!(on_desk(screen(&session, cx)));
    heads.send(9);
    cx.run_until_parked();
    assert_eq!(
        height(&session, cx),
        9,
        "the heads were not followed on the confirming answer"
    );
}

#[gpui_kit::test]
fn a_saved_network_whose_node_does_not_answer_stays_on_the_desk(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:12";
    saved(SAVED, true, [0; 32]);
    let session = cx.update(session);
    let (source, asked) = source(|n| match n {
        0 => Err(noded_client::Error::Unreachable(noded_client::words::own(
            "error sending request for url",
        ))),
        _ => Ok(status(7)),
    });
    let (fed, heads) = heads();
    session.update(cx, |session, cx| {
        session.heads_through(fed);
        session.connect_through(SAVED.into(), source, cx)
    });
    cx.run_until_parked();
    let lost = state(&session, cx);
    assert!(
        lost.connected && lost.link == Link::Away(Silence::Unexplained),
        "{lost:?}"
    );
    assert!(
        lost.error.is_empty(),
        "a saved network's miss was said as a failure"
    );
    assert!(on_desk(screen(&session, cx)));
    heads.send(7);
    cx.run_until_parked();
    assert!(
        state(&session, cx).link == Link::Connected,
        "a head did not read the node answering"
    );
    assert_eq!(asked.get(), 2, "the head asked no status to confirm");
    assert_eq!(
        chain(&session, cx).read_with(cx, |chain, _| chain.height),
        7
    );
}

#[gpui_kit::test]
fn another_network_that_is_away_says_nothing_of_the_saved_one_in_hand(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:23";
    saved(SAVED, true, [0; 32]);
    let session = cx.update(session);
    let (own, asked) = source(|_| Ok(status(7)));
    let (away, _) = source(|_| {
        Err(noded_client::Error::Unreachable(noded_client::words::own(
            "error sending request",
        )))
    });
    let (fed, heads) = heads();
    session.update(cx, |session, cx| {
        session.heads_through(fed);
        session.connect_through(SAVED.into(), own, cx);
        session.connect_through(OTHER.into(), away, cx);
    });
    cx.run_until_parked();
    let kept = state(&session, cx);
    assert_eq!(
        (&*kept.connected_rpc, &kept.link),
        (SAVED, &Link::Connected)
    );
    assert!(!kept.connecting, "{kept:?}");
    assert_eq!(asked.get(), 2, "the one in hand was not asked again");
    assert_eq!(height(&session, cx), 7);
    heads.send(9);
    cx.run_until_parked();
    assert_eq!(
        height(&session, cx),
        9,
        "another node's heads were followed"
    );
}

fn one_contract_behind(status: NodeStatus) -> Result<NodeStatus, noded_client::Error> {
    let behind = NodeStatus {
        contract: noded_client::wire::NODE_CONTRACT - 1,
        ..status
    };
    abi::decode(&abi::encode(&behind)).map_err(noded_client::Error::Decode)
}

#[gpui_kit::test]
fn a_saved_node_on_another_contract_is_taken_up(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:16";
    saved(SAVED, true, [0; 32]);
    let session = cx.update(session);
    let (source, _) = source(|_| one_contract_behind(status(7)));
    session.update(cx, |session, cx| {
        session.connect_through(SAVED.into(), source, cx)
    });
    cx.run_until_parked();
    let taken = state(&session, cx);
    assert!(taken.connected && taken.error.is_empty(), "{taken:?}");
    assert!(on_desk(screen(&session, cx)));
}

#[gpui_kit::test]
fn a_node_that_moves_to_another_contract_stays_followed(cx: &mut TestAppContext) {
    let (session, asked, heads) = following(
        |n| match n {
            0 => Ok(testnet(7)),
            n => one_contract_behind(testnet(7 + n as u64)),
        },
        cx,
    );
    for height in [8, 9] {
        heads.lose();
        cx.run_until_parked();
        heads.send(height);
        cx.run_until_parked();
    }
    let followed = state(&session, cx);
    assert!(
        followed.connected && followed.link == Link::Connected,
        "{followed:?}"
    );
    assert!(followed.error.is_empty(), "{:?}", followed.error);
    assert!(asked.get() >= 2, "the moved node was not asked on");
    assert_eq!(height(&session, cx), 9);
}

#[gpui_kit::test]
fn a_saved_node_that_answers_another_chain_is_taken_up_afresh(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:13";
    saved(SAVED, true, [1; 32]);
    let session = cx.update(session);
    let (source, _) = source(|_| Ok(status(7)));
    session.update(cx, |session, cx| {
        session.connect_through(SAVED.into(), source, cx)
    });
    assert_eq!(
        state(&session, cx).chain,
        crate::runtime::chain_named("testkit", &[1; 32])
    );
    cx.run_until_parked();
    let taken = state(&session, cx);
    assert!(taken.connected && !taken.connecting);
    assert_eq!(
        taken.chain,
        crate::runtime::chain_named("testkit", &[0; 32])
    );
    assert!(
        !on_desk(screen(&session, cx)),
        "the other chain kept the presumed desk"
    );
}

#[gpui_kit::test]
fn a_saved_node_that_answers_another_genesis_of_its_chain_id_is_not_taken_up(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:17";
    saved(SAVED, true, [0; 32]);
    let known = crate::backend::networks();
    let session = cx.update(session);
    let twin = std::array::from_fn(|at| if at < 4 { 0 } else { 9 });
    let (source, _) = source(move |_| {
        Ok(NodeStatus {
            genesis: twin,
            ..status(7)
        })
    });
    session.update(cx, |session, cx| {
        session.connect_through(SAVED.into(), source, cx)
    });
    cx.run_until_parked();
    let refused = state(&session, cx);
    assert!(!refused.connected, "{refused:?}");
    assert!(
        refused.error.english().contains("another network"),
        "{refused:?}"
    );
    assert_eq!(crate::backend::networks(), known);
}

#[gpui_kit::test]
fn a_switch_to_a_network_signed_in_on_here_lands_on_its_desk(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SIGNED_IN: &str = "http://127.0.0.1:17";
    saved(SIGNED_IN, true, [0; 32]);
    let (session, _, _heads) = following(|_| Ok(testnet(7)), cx);
    let (other, _) = source(|_| Ok(status(7)));
    session.update(cx, |session, cx| {
        session.connect_through(SIGNED_IN.into(), other, cx)
    });
    assert!(state(&session, cx).connecting);
    cx.run_until_parked();
    let landed = state(&session, cx);
    assert!(landed.connected && !landed.connecting);
    assert_eq!(landed.connected_rpc, SIGNED_IN);
    let shown = screen(&session, cx);
    assert!(on_desk(shown), "the switch showed the key step: {shown:?}");
}

#[gpui_kit::test]
fn a_switch_to_a_network_that_is_over_lands_though_nothing_answers_there(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const OVER: &str = "http://127.0.0.1:19";
    let genesis = [19; 32];
    saved(OVER, true, genesis);
    let chain = crate::runtime::chain_named("testkit", &genesis);
    let ended = crate::backend::NetworkEnded {
        at: 1_798_731_840_000,
        ..Default::default()
    };
    crate::backend::note_ended(&chain, Some(ended));
    let (session, _, _heads) = following(|_| Ok(testnet(7)), cx);
    session.update(cx, |session, cx| {
        session.connect_through(OVER.into(), unanswered(), cx)
    });
    cx.run_until_parked();
    let landed = state(&session, cx);
    assert_eq!(landed.connected_rpc, OVER);
    let known = session.read_with(cx, |session, _| session.known());
    let end = known.read_with(cx, |known, _| known.get().end_in(&landed));
    assert!(end.is_some(), "nothing says that it ended: {landed:?}");
}

#[test]
fn who_ended_a_network_stays_known_though_a_later_read_brings_no_name() {
    let genesis = [21; 32];
    saved("http://127.0.0.1:21", true, genesis);
    let chain = crate::runtime::chain_named("testkit", &genesis);
    let ended = |at, name: Option<&str>| crate::backend::NetworkEnded {
        by: Some(9),
        name: name.map(str::to_owned),
        at,
    };
    let named = ended(7, Some("Nari"));
    assert!(crate::backend::note_ended(&chain, Some(named)));
    assert!(!crate::backend::note_ended(&chain, Some(ended(7, None))));
    assert!(
        crate::backend::note_ended(&chain, Some(ended(8, None))),
        "another end takes the name of the one before"
    );
}

#[gpui_kit::test]
fn a_second_node_of_the_network_in_hand_keeps_the_screen_it_was_on(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const FIRST: &str = "http://127.0.0.1:18";
    const SECOND: &str = "http://127.0.0.1:20";
    let session = cx.update(session);
    let (first, _) = source(|_| Ok(status(7)));
    session.update(cx, |session, cx| {
        session.connect_through(FIRST.into(), first, cx)
    });
    cx.run_until_parked();
    let before = screen(&session, cx);
    assert!(!on_desk(before), "{before:?}");
    saved(SECOND, true, [0; 32]);
    let known = session.read_with(cx, |session, _| session.known());
    known.update(cx, |known, cx| known.reread(cx));
    let (second, _) = source(|_| Ok(status(7)));
    session.update(cx, |session, cx| {
        session.connect_through(SECOND.into(), second, cx)
    });
    cx.run_until_parked();
    assert_eq!(state(&session, cx).connected_rpc, SECOND);
    assert_eq!(
        screen(&session, cx),
        before,
        "another node of the same network moved the screen"
    );
}

#[gpui_kit::test]
fn a_saved_network_never_signed_in_waits_on_the_key_step(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:14";
    saved(SAVED, false, [0; 32]);
    let session = cx.update(session);
    let (source, _) = source(|_| Ok(status(7)));
    session.update(cx, |session, cx| {
        session.connect_through(SAVED.into(), source, cx)
    });
    let shown = screen(&session, cx);
    assert_eq!(shown, Screen::Unlock { awaiting: false });
    assert!(
        state(&session, cx).connected,
        "its reads did not start at launch"
    );
}

fn asked_by(
    session: &Entity<Session>,
    cx: &mut TestAppContext,
) -> std::sync::mpsc::Receiver<String> {
    let (tell, asked) = std::sync::mpsc::channel();
    session.update(cx, |session, _| {
        session.client_through(move |seat, origin| {
            let tell = tell.clone();
            let asked = move |url: &str| _ = tell.send(url.to_owned());
            seat.client(origin).unanswered(asked)
        })
    });
    asked
}

#[gpui_kit::test]
fn a_new_block_asks_whether_a_network_answers_without_a_key_only_where_that_failed(
    cx: &mut TestAppContext,
) {
    const SAVED: &str = "http://127.0.0.1:54";
    saved(SAVED, false, [0; 32]);
    let keys = crate::backend::KeySeats::default();
    let seat = keys.of(&crate::runtime::chain_named("testkit", &[0; 32]), "testkit");
    let person = crate::backend::Asks::Person;
    let _never_opens = seat.open_key(crate::backend::rpc_client(""), "", false, person);
    let session = cx.update(|cx| session_of(keys, cx));
    let asked = asked_by(&session, cx);
    let (source, _) = source(|_| Ok(status(7)));
    let (fed, heads) = heads();
    session.update(cx, |session, cx| {
        session.heads_through(fed);
        session.connect_through(SAVED.into(), source, cx)
    });
    cx.run_until_parked();
    assert_eq!(screen(&session, cx), Screen::Unlock { awaiting: false });
    assert_ne!(asked.try_iter().count(), 0, "the key step came up unasked");
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    for (block, said, asks) in [
        (8, None, 0),
        (9, Some(Ok(true)), 0),
        (10, Some(Err(Phrase::as_is("no answer"))), 1),
        (11, None, 0),
    ] {
        let case = format!("block {block} after {said:?}");
        if let Some(said) = said {
            account.update(cx, |account, cx| {
                account.heard_whether_it_answers_without_key(said, cx)
            });
        }
        heads.send(block);
        cx.run_until_parked();
        assert_eq!(asked.try_iter().count(), asks, "{case}");
    }
}

#[gpui_kit::test]
fn whether_a_network_answers_without_a_key_is_asked_once_somebody_sees_its_key_step(
    cx: &mut TestAppContext,
) {
    const SAVED: &str = "http://127.0.0.1:53";
    let cases = [
        (false, true, [1, 0]),
        (false, false, [0, 1]),
        (true, true, [0, 0]),
    ];
    for (signed_in, has_a_window, asks) in cases {
        saved(SAVED, signed_in, [0; 32]);
        let keys = crate::backend::KeySeats::default();
        let seat = keys.of(&crate::runtime::chain_named("testkit", &[0; 32]), "testkit");
        let person = crate::backend::Asks::Person;
        let _never_opens = seat.open_key(crate::backend::rpc_client(""), "", false, person);
        let session = cx.update(|cx| session_of(keys, cx));
        let asked = asked_by(&session, cx);
        let (_, account, _) = session.read_with(cx, |session, _| session.parts());
        if !has_a_window {
            account.update(cx, |account, _| account.leave_unattended());
        }
        session.update(cx, |session, cx| session.connect(SAVED.into(), cx));
        cx.run_until_parked();
        assert_eq!(on_desk(screen(&session, cx)), signed_in);
        let before: Vec<_> = asked.try_iter().collect();
        account.update(cx, |account, cx| account.attend(cx));
        cx.run_until_parked();
        let after: Vec<_> = asked.try_iter().collect();
        let case = format!("signed in {signed_in}, a window {has_a_window}");
        assert_eq!(
            [before.len(), after.len()],
            asks,
            "{case}: {before:?} {after:?}"
        );
    }
}

#[gpui_kit::test]
fn a_link_that_only_reads_opens_the_desk_with_no_key_until_the_network_answers_it_no_more(
    cx: &mut TestAppContext,
) {
    use crate::session::Standing;
    const SAVED: &str = "http://127.0.0.1:52";
    saved(SAVED, false, [0; 32]);
    crate::contract::testing::reads_only_for_test(true);
    crate::contract::testing::floats_for_test(false);
    let session = cx.update(|cx| session_of(crate::backend::KeySeats::default(), cx));
    let asked = asked_by(&session, cx);
    let (source, _) = source(|_| Ok(status(7)));
    session.update(cx, |session, cx| {
        session.connect_through(SAVED.into(), source, cx)
    });
    cx.run_until_parked();
    assert_ne!(asked.try_iter().count(), 0, "the network was not asked");
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    let unanswered = Err(Phrase::as_is("no answer"));
    let ended = Screen::Unlock { awaiting: false };
    for (said, shows) in [
        (None, Screen::Desk),
        (Some(Ok(true)), Screen::Desk),
        (Some(unanswered), Screen::Desk),
        (Some(Ok(false)), ended),
    ] {
        let case = format!("{said:?}");
        if let Some(said) = said {
            account.update(cx, |account, cx| {
                account.heard_whether_it_answers_without_key(said, cx)
            });
        }
        account.update(cx, |account, cx| account.resolve_unanswered(cx));
        cx.run_until_parked();
        assert_eq!(screen(&session, cx), shows, "{case}");
        account.read_with(cx, |account, _| {
            assert_eq!(account.get().standing(), Standing::ReadsOnly, "{case}");
            assert_eq!((account.key(), account.signer()), (None, ""), "{case}");
        });
    }
    crate::contract::testing::reads_only_for_test(false);
    crate::contract::testing::floats_for_test(true);
}

#[gpui_kit::test]
fn a_presumed_desk_whose_key_holds_no_account_goes_to_the_account_step(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:15";
    saved(SAVED, true, [0; 32]);
    let session = cx.update(session);
    let (source, _) = source(|_| Ok(status(7)));
    session.update(cx, |session, cx| {
        session.connect_through(SAVED.into(), source, cx)
    });
    cx.run_until_parked();
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    let key = account.read_with(cx, |account, _| account.get().signer_key().to_owned());
    account.update(cx, |account, cx| account.resolved(SAVED, &key, None, cx));
    assert_eq!(
        screen(&session, cx),
        Screen::Account {
            step: AccountStep::Name
        }
    );
}

#[gpui_kit::test]
fn a_network_told_not_now_opens_on_its_desk_until_it_names_an_account(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:52";
    const NAMING: Screen = Screen::Account {
        step: AccountStep::Name,
    };
    let opened = |cx: &mut TestAppContext| {
        saved(SAVED, true, [0; 32]);
        let session = cx.update(session);
        let (source, _) = source(|_| Ok(status(7)));
        session.update(cx, |session, cx| {
            session.connect_through(SAVED.into(), source, cx)
        });
        cx.run_until_parked();
        let (_, account, _) = session.read_with(cx, |session, _| session.parts());
        (session, account)
    };
    let resolved =
        |account: &Entity<Account>, named: Option<(u64, String)>, cx: &mut TestAppContext| {
            account.update(cx, |account, cx| {
                let key = account.get().signer_key().to_owned();
                account.resolved(SAVED, &key, named, cx)
            });
        };
    let (session, account) = opened(cx);
    resolved(&account, None, cx);
    assert_eq!(screen(&session, cx), NAMING);
    account.update(cx, |account, cx| account.create_later(cx));
    assert!(on_desk(screen(&session, cx)));

    let (session, account) = opened(cx);
    resolved(&account, None, cx);
    assert!(
        on_desk(screen(&session, cx)),
        "the network asked again after \"Not now\""
    );

    resolved(&account, Some((18, "eddy".into())), cx);
    let (session, account) = opened(cx);
    resolved(&account, None, cx);
    assert_eq!(
        screen(&session, cx),
        NAMING,
        "an account was held there since"
    );
}

#[gpui_kit::test]
fn a_visitor_is_asked_to_keep_keys_only_once_there_is_an_account_to_keep(cx: &mut TestAppContext) {
    use super::KeysKept;
    use crate::contract::testing::keeps_keys_for_test;
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:61";
    keeps_keys_for_test(Some(false));
    saved(SAVED, true, [0; 32]);
    crate::backend::note_without_account(SAVED);
    let opened = |named: Option<(u64, String)>, cx: &mut TestAppContext| {
        let session = cx.update(session);
        let (source, _) = source(|_| Ok(status(7)));
        session.update(cx, |session, cx| {
            session.connect_through(SAVED.into(), source, cx)
        });
        cx.run_until_parked();
        let (_, account, _) = session.read_with(cx, |session, _| session.parts());
        account.update(cx, |account, cx| {
            let key = account.get().signer_key().to_owned();
            account.resolved(SAVED, &key, named, cx)
        });
        assert!(on_desk(screen(&session, cx)));
        (session, account)
    };
    let kept = |account: &Entity<super::Account>, cx: &TestAppContext| {
        account.read_with(cx, |account, _| account.get().keys_kept)
    };
    let (_visits, visitor) = opened(None, cx);
    assert_eq!(kept(&visitor, cx), KeysKept::Unasked);
    visitor.update(cx, |account, cx| account.create_account(cx));
    assert_eq!(kept(&visitor, cx), KeysKept::Unpromised);

    let (_stays, member) = opened(Some((18, "eddy".into())), cx);
    assert_eq!(kept(&member, cx), KeysKept::MayGo);
    keeps_keys_for_test(Some(true));
}

#[gpui_kit::test]
fn a_network_whose_node_is_away_stands_on_the_account_last_named_there(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:44";
    saved(SAVED, true, [0; 32]);
    let opened = |answers: bool, cx: &mut TestAppContext| {
        let session = cx.update(session);
        let (source, _) = source(move |_| match answers {
            true => Ok(status(7)),
            false => Err(noded_client::Error::Unreachable(
                ducktape_locale::Phrase::as_is("the node is away"),
            )),
        });
        session.update(cx, |session, cx| {
            session.connect_through(SAVED.into(), source, cx)
        });
        cx.run_until_parked();
        let (_, account, _) = session.read_with(cx, |session, _| session.parts());
        (session, account)
    };
    let named = |account: &Entity<super::Account>, cx: &TestAppContext| {
        account.read_with(cx, |account, _| account.get().account.clone())
    };
    let eddy = Some((18, "eddy".to_owned()));
    let (_answered, account) = opened(true, cx);
    let key = account.read_with(cx, |account, _| account.get().signer_key().to_owned());
    account.update(cx, |account, cx| {
        account.resolved(SAVED, &key, eddy.clone(), cx)
    });
    let (away, account) = opened(false, cx);
    assert_eq!(named(&account, cx), Some(eddy));
    assert!(on_desk(screen(&away, cx)));
    account.update(cx, |account, cx| account.resolved(SAVED, &key, None, cx));
    let (_again, account) = opened(false, cx);
    assert_eq!(
        named(&account, cx),
        None,
        "an account the node no longer names"
    );
}

#[gpui_kit::test]
fn a_node_away_as_the_app_opens_is_asked_at_the_block_time_its_network_last_said(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:46";
    const LAST_SAID_MS: u64 = 400;
    saved(SAVED, true, [0; 32]);
    let opened = |answers: bool, cx: &mut TestAppContext| {
        let session = cx.update(session);
        let (source, _) = source(move |_| match answers {
            true => Ok(NodeStatus {
                block_time_ms: LAST_SAID_MS,
                ..status(7)
            }),
            false => Err(noded_client::Error::Unreachable(own("the node is away"))),
        });
        session.update(cx, |session, cx| {
            session.connect_through(SAVED.into(), source, cx)
        });
        cx.run_until_parked();
        session
    };
    let _answered = opened(true, cx);
    let away = opened(false, cx);
    let (_, account, _) = away.read_with(cx, |session, _| session.parts());
    let client = account.read_with(cx, |account, _| account.client());
    assert_eq!(client.block_time(), Some(LAST_SAID_MS));
}

#[tokio::test]
async fn a_session_goes_on_reaching_for_a_node_never_heard_whose_block_time_is_known() {
    use futures::StreamExt as _;
    const NOBODY: &str = "http://127.0.0.1:9/never-heard";
    let client = crate::backend::rpc_client(NOBODY);
    client.presume_block_time(1);
    let mut heard = (Reach::nodes().heads)(NOBODY)();
    for _ in 0..4 {
        assert!(matches!(heard.next().await, Some(Err(_))));
    }
}

#[gpui_kit::test]
fn the_account_held_on_a_network_is_known_after_a_restart_until_it_is_deleted(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:43";
    saved(SAVED, true, [0; 32]);
    let started = |cx: &mut TestAppContext| {
        let session = cx.update(session);
        let (source, _) = source(|_| Ok(status(7)));
        session.update(cx, |session, cx| {
            session.connect_through(SAVED.into(), source, cx)
        });
        cx.run_until_parked();
        let (_, account, _) = session.read_with(cx, |session, _| session.parts());
        (session, account)
    };
    let last = |account: &Entity<super::Account>, cx: &mut TestAppContext| {
        account.read_with(cx, |account, cx| account.last_account(cx))
    };
    let (_running, account) = started(cx);
    assert_eq!(last(&account, cx), None);
    let key = account.read_with(cx, |account, _| account.get().signer_key().to_owned());
    account.update(cx, |account, cx| {
        account.resolved(SAVED, &key, Some((4, "mina".into())), cx)
    });
    let (_restarted, account) = started(cx);
    let held = account.read_with(cx, |account, _| account.get().account.clone());
    let mina = Some((4, "mina".to_owned()));
    assert_eq!(held, Some(mina), "as last named, nobody has answered yet");
    assert_eq!(last(&account, cx), Some(4));
    account.update(cx, |account, cx| account.deleted(SAVED, cx));
    assert_eq!(last(&account, cx), None, "a new account may be named here");
}

#[gpui_kit::test]
fn a_presumed_desk_whose_key_does_not_open_shows_the_key_step_until_sign_in_opens_it(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:41";
    saved(SAVED, true, [0; 32]);
    let session = cx.update(session);
    let (source, _) = source(|_| Ok(status(7)));
    session.update(cx, |session, cx| {
        session.connect_through(SAVED.into(), source, cx)
    });
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    let waits = |cx: &mut TestAppContext| {
        account.read_with(cx, |account, _| account.get().desk_waits_on_key())
    };
    let opening = screen(&session, cx);
    assert!(
        on_desk(opening) && waits(cx),
        "the opening key showed no loading state: {opening:?}"
    );
    let answer = |opened: Result<Option<std::sync::Arc<dyn noded_client::Signer>>, Phrase>,
                  cx: &mut TestAppContext| {
        let seat = account.read_with(cx, |account, _| account.seat().clone());
        seat.answer_open(opened.map_err(Into::into));
        account.update(cx, |account, cx| account.seat_moved(cx));
    };
    answer(Err(Phrase::as_is("the system did not hand it over")), cx);
    assert_eq!(screen(&session, cx), Screen::Unlock { awaiting: false });
    account.update(cx, |account, cx| account.sign_in(cx));
    answer(Ok(None), cx);
    assert_eq!(screen(&session, cx), Screen::Unlock { awaiting: false });
    account.update(cx, |account, cx| account.sign_in(cx));
    cx.run_until_parked();
    let key = account.read_with(cx, |account, _| account.get().signer_key().to_owned());
    assert!(!key.is_empty(), "Sign in did not open the key again");
    let shown = screen(&session, cx);
    assert!(
        on_desk(shown),
        "the opened key left the key step up: {shown:?}"
    );
    assert!(!waits(cx), "the opened key left the loading state up");
}

#[gpui_kit::test]
fn a_session_dropped_from_a_network_leaves_the_key_open_until_lock(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:42";
    saved(SAVED, true, [0; 32]);
    let keys = crate::backend::KeySeats::default();
    let on_saved = |cx: &mut TestAppContext| {
        let session = cx.update(|cx| session_of(keys.clone(), cx));
        let (source, _) = source(|_| Ok(status(7)));
        session.update(cx, |session, cx| {
            session.connect_through(SAVED.into(), source, cx)
        });
        session
    };
    let staying = on_saved(cx);
    let candidate = on_saved(cx);
    cx.run_until_parked();
    candidate.update(cx, |session, cx| session.disconnect(cx));
    let (_, account, _) = staying.read_with(cx, |session, _| session.parts());
    let seat = account.read_with(cx, |account, _| account.seat().clone());
    let key = account.read_with(cx, |account, _| account.get().signer_key().to_owned());
    assert!(!key.is_empty());
    assert!(
        seat.seated(),
        "the dropped session took the seat of the one that stays"
    );
    staying.update(cx, |session, cx| session.disconnect(cx));
    assert!(
        seat.seated(),
        "the last session leaving put away the key this run opened"
    );
    keys.lock_signer();
    assert!(!seat.seated());
}

#[gpui_kit::test]
fn a_lock_in_another_session_puts_this_key_away_and_unlock_opens_it_again(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:43";
    saved(SAVED, true, [0; 32]);
    let keys = crate::backend::KeySeats::default();
    let on_saved = |cx: &mut TestAppContext| {
        let session = cx.update(|cx| session_of(keys.clone(), cx));
        let (source, _) = source(|_| Ok(status(7)));
        session.update(cx, |session, cx| {
            session.connect_through(SAVED.into(), source, cx)
        });
        session
    };
    let staying = on_saved(cx);
    let locking = on_saved(cx);
    cx.run_until_parked();
    let (_, account, _) = staying.read_with(cx, |session, _| session.parts());
    let seat = account.read_with(cx, |account, _| account.seat().clone());
    let key = |cx: &mut TestAppContext| {
        account.read_with(cx, |account, _| account.get().signer_key().to_owned())
    };
    assert!(!key(cx).is_empty());
    let (_, other, _) = locking.read_with(cx, |session, _| session.parts());
    other.update(cx, |account, cx| account.lock(cx));
    cx.run_until_parked();
    assert!(!seat.seated());
    assert!(
        key(cx).is_empty(),
        "the lock left this session showing a key it cannot sign with"
    );
    assert_eq!(screen(&staying, cx), Screen::Unlock { awaiting: false });
    assert!(account.update(cx, |account, cx| account.unlock(cx)));
    cx.run_until_parked();
    assert!(!key(cx).is_empty(), "Unlock did not open the key again");
    assert!(seat.seated());
}

#[gpui_kit::test]
fn the_views_read_a_node_once_this_devices_key_is_open_and_at_once_where_the_person_is_asked(
    cx: &mut TestAppContext,
) {
    use crate::contract::testing::each_key_asks_for_test;
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:55";
    for asks_the_person in [false, true] {
        each_key_asks_for_test(asks_the_person);
        saved(SAVED, true, [0; 32]);
        let session = cx.update(session);
        let _asked = asked_by(&session, cx);
        let (source, _) = source(|_| Ok(status(7)));
        session.update(cx, |session, cx| {
            session.on_its_runtime();
            session.connect_through(SAVED.into(), source, cx)
        });
        let network = session.read_with(cx, |session, _| session.network().clone());
        assert_eq!(network.reached().is_some(), asks_the_person, "it opens");
        cx.run_until_parked();
        assert!(network.reached().is_some(), "nothing is read with the key");
    }
    each_key_asks_for_test(false);
}

#[gpui_kit::test]
fn an_open_outlives_the_session_that_started_it(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:45";
    saved(SAVED, true, [0; 32]);
    let keys = crate::backend::KeySeats::default();
    let on_saved = |cx: &mut TestAppContext| {
        let session = cx.update(|cx| session_of(keys.clone(), cx));
        let (source, _) = source(|_| Ok(status(7)));
        session.update(cx, |session, cx| {
            session.connect_through(SAVED.into(), source, cx)
        });
        session
    };
    let starting = on_saved(cx);
    let staying = on_saved(cx);
    let (_, held, _) = staying.read_with(cx, |session, _| session.parts());
    let seat = held.read_with(cx, |account, _| account.seat().clone());
    assert_eq!(seat.key_seat(), crate::backend::KeySeat::Opening);
    starting.update(cx, |session, cx| session.disconnect(cx));
    cx.run_until_parked();
    let (_, account, _) = staying.read_with(cx, |session, _| session.parts());
    let key = account.read_with(cx, |account, _| account.get().signer_key().to_owned());
    assert!(
        !key.is_empty(),
        "the open ended with the session that started it"
    );
    assert!(seat.seated());
}

#[gpui_kit::test]
fn the_shown_key_is_always_the_one_the_seat_holds(cx: &mut TestAppContext) {
    use commonware_cryptography::{Signer as _, ed25519};
    use gpui_kit::AppContext as _;
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:44";
    saved(SAVED, true, [0; 32]);
    let session = cx.update(session);
    let (source, _) = source(|_| Ok(status(7)));
    session.update(cx, |session, cx| {
        session.connect_through(SAVED.into(), source, cx)
    });
    cx.run_until_parked();
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    let seat = account.read_with(cx, |account, _| account.seat().clone());
    let key = |cx: &mut TestAppContext| {
        account.read_with(cx, |account, _| account.get().signer_key().to_owned())
    };
    assert!(!key(cx).is_empty());
    let other: std::sync::Arc<dyn noded_client::Signer> =
        std::sync::Arc::new(ed25519::PrivateKey::from_seed(9));
    cx.update(|cx| {
        let seated = seat.clone();
        cx.background_spawn(async move { seated.seat_key(other).await })
            .detach()
    });
    cx.run_until_parked();
    assert!(seat.seated());
    assert_eq!(
        seat.key_seat(),
        crate::backend::KeySeat::Open(key(cx)),
        "the account showed a key the seat does not hold"
    );
}

thread_local! {
    static WATCHED: RefCell<Vec<(String, tokio::sync::mpsc::Sender<()>)>> =
        const { RefCell::new(Vec::new()) };
}

pub(super) fn watched(_: &crate::backend::RpcClient, program: &str) -> crate::runtime::Writes {
    let (tell, writes) = crate::runtime::Writes::idle();
    WATCHED.with(|watched| watched.borrow_mut().push((program.to_owned(), tell)));
    writes
}

fn watching() -> Vec<(String, bool)> {
    WATCHED.with(|watched| {
        watched
            .borrow()
            .iter()
            .map(|(program, tell)| (program.clone(), !tell.is_closed()))
            .collect()
    })
}

#[gpui_kit::test]
fn a_moved_identity_role_moves_the_watch_the_session_follows(cx: &mut TestAppContext) {
    WATCHED.with(|watched| watched.borrow_mut().clear());
    let binding = |identity: &str, height: u64| NodeStatus {
        roles: abi::Roles::from_iter([
            (abi::role::PROGRAMS, "programs"),
            (abi::role::IDENTITY, identity),
        ]),
        ..testnet(height)
    };
    let session = cx.update(session);
    let (source, _) = source(move |n| match n {
        0 => Ok(binding("identity", 7)),
        _ => Ok(binding("owner/identity", 7 + n as u64)),
    });
    session.update(cx, |session, cx| {
        session.watching_with(crate::backend::rpc_client(ORIGIN), watched);
        session.seed_connected(on_node(), source, cx);
        session.ask_status(cx);
    });
    cx.run_until_parked();
    let own = |program: &str, open: bool| (program.to_owned(), open);
    assert_eq!(watching(), [own("programs", true), own("identity", true)]);
    written("programs");
    cx.run_until_parked();
    assert_eq!(
        watching(),
        [
            own("programs", false),
            own("identity", false),
            own("programs", true),
            own("owner/identity", true),
        ],
        "the watch did not follow identity's move"
    );
    written("programs");
    cx.run_until_parked();
    assert_eq!(watching().len(), 4, "an unmoved binding re-armed");
}

fn handed(
    cx: &mut TestAppContext,
) -> (
    Entity<Session>,
    crate::backend::NetworkSeat,
    crate::backend::RpcClient,
) {
    WATCHED.with(|watched| watched.borrow_mut().clear());
    let keys = crate::backend::KeySeats::default();
    let seat = keys.of("session-test", "session-test");
    let client = seat.client(ORIGIN);
    let session = cx.update(|cx| session_of(keys, cx));
    let (source, _) = source(|_| {
        Ok(NodeStatus {
            roles: abi::Roles::from_iter([
                (abi::role::PROGRAMS, "programs"),
                (abi::role::IDENTITY, "identity"),
            ]),
            ..testnet(7)
        })
    });
    session.update(cx, |session, cx| {
        session.on_its_runtime();
        session.watching_with(client.clone(), watched);
        session.seed_connected(on_node(), source, cx);
        session.ask_status(cx);
    });
    cx.run_until_parked();
    let taken = session.update(cx, |session, cx| session.hand_runtime(&client, &seat, cx));
    assert!(taken);
    WATCHED.with(|watched| watched.borrow_mut().clear());
    (session, seat, client)
}

fn times_handed_again() -> usize {
    watching()
        .iter()
        .filter(|(program, _)| program == "identity")
        .count()
}

async fn reads_by(
    seed: u64,
    account: Option<u64>,
    (session, seat): (&Entity<Session>, &crate::backend::NetworkSeat),
    cx: &mut TestAppContext,
) {
    use commonware_cryptography::{Signer as _, ed25519};
    let key = ed25519::PrivateKey::from_seed(seed);
    seat.seat_key(std::sync::Arc::new(key)).await;
    let state = AccountState {
        key: seat.key_seat(),
        account: Some(account.map(|number| (number, "ada".to_owned()))),
        ..AccountState::default()
    };
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    account.update(cx, |account, cx| account.seed(state, None, None, cx));
    cx.run_until_parked();
}

fn refused_to(key: &[u8], client: &crate::backend::RpcClient, cx: &mut TestAppContext) {
    let sentence = "this network answers its own accounts alone";
    client.refused(key, abi::Refusal::new(abi::reason::UNAUTHORIZED, sentence));
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn what_a_node_refused_one_reader_is_asked_again_once_another_reads(cx: &mut TestAppContext) {
    let (session, seat, client) = handed(cx);
    let on = (&session, &seat);
    let stand_in = seat.query_signer().public_key();
    refused_to(&stand_in, &client, cx);
    assert_eq!(times_handed_again(), 0, "the same reader asked again");
    reads_by(1, None, on, cx).await;
    assert_eq!(times_handed_again(), 1, "the opened key asked nothing");
    refused_to(&stand_in, &client, cx);
    assert_eq!(times_handed_again(), 1, "a late refusal asked twice");
    let opened = seat.query_signer().public_key();
    refused_to(&opened, &client, cx);
    assert_eq!(times_handed_again(), 1, "the same reader asked again");
    reads_by(1, Some(7), on, cx).await;
    assert_eq!(times_handed_again(), 2, "the key's account asked nothing");
    refused_to(&opened, &client, cx);
    assert_eq!(times_handed_again(), 2, "the same account asked again");
    reads_by(2, Some(8), on, cx).await;
    assert_eq!(times_handed_again(), 3, "the next key asked nothing");
}

#[gpui_kit::test]
async fn a_refusal_that_comes_once_another_key_reads_has_it_ask_again(cx: &mut TestAppContext) {
    let (session, seat, client) = handed(cx);
    let stand_in = seat.query_signer().public_key();
    reads_by(1, Some(7), (&session, &seat), cx).await;
    assert_eq!(times_handed_again(), 0, "nothing was refused");
    let elsewhere = seat.seats().of("another", "another").client(ORIGIN);
    refused_to(&stand_in, &elsewhere, cx);
    assert_eq!(times_handed_again(), 0, "another network's refusal");
    refused_to(&stand_in, &client, cx);
    assert_eq!(times_handed_again(), 1, "what was refused stays refused");
}

#[gpui_kit::test]
async fn a_refusal_that_comes_once_the_keys_account_is_known_has_it_ask_again(
    cx: &mut TestAppContext,
) {
    let (session, seat, client) = handed(cx);
    let on = (&session, &seat);
    reads_by(1, None, on, cx).await;
    let opened = seat.query_signer().public_key();
    reads_by(1, Some(7), on, cx).await;
    assert_eq!(times_handed_again(), 0, "nothing was refused");
    refused_to(&opened, &client, cx);
    assert_eq!(times_handed_again(), 1, "what was refused stays refused");
    refused_to(&opened, &client, cx);
    assert_eq!(times_handed_again(), 1, "the same account asked again");
}

#[gpui_kit::test]
fn an_app_that_reads_by_a_link_asks_whether_it_still_may_as_a_read_is_refused(
    cx: &mut TestAppContext,
) {
    crate::contract::testing::reads_only_for_test(true);
    crate::contract::testing::floats_for_test(false);
    let (session, seat, client) = handed(cx);
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    let (tell, asked) = std::sync::mpsc::channel();
    let node = seat
        .client(ORIGIN)
        .unanswered(move |url: &str| _ = tell.send(url.to_owned()));
    account.update(cx, |account, cx| {
        account.take_up("the-link".into(), node, seat.clone(), ComingIn::Done, cx)
    });
    cx.run_until_parked();
    assert_eq!(asked.try_iter().count(), 1, "the network was not asked");
    let link = seat.query_signer().public_key();
    let hears = |answers: bool, cx: &mut TestAppContext| {
        account.update(cx, |account, cx| {
            account.heard_whether_it_answers_without_key(Ok(answers), cx)
        });
        cx.run_until_parked();
    };
    refused_to(&link, &client, cx);
    assert_eq!(asked.try_iter().count(), 0, "it asked while it asks");
    hears(true, cx);
    refused_to(&[1], &client, cx);
    assert_eq!(asked.try_iter().count(), 0, "another key was refused");
    refused_to(&link, &client, cx);
    assert_eq!(asked.try_iter().count(), 1, "the link's key was refused");
    hears(true, cx);
    session.update(cx, |session, cx| session.hand_runtime(&client, &seat, cx));
    cx.run_until_parked();
    assert_eq!(asked.try_iter().count(), 0, "nothing was refused");
    WATCHED.with(|watched| watched.borrow_mut().clear());
    cx.run_until_parked();
    assert_eq!(asked.try_iter().count(), 1, "identity is heard no more");
    assert_eq!(screen(&session, cx), Screen::Desk);
    hears(false, cx);
    let shown = Screen::Unlock { awaiting: false };
    assert_eq!(screen(&session, cx), shown);
    assert_eq!(asked.try_iter().count(), 1, "the key screen asks too");
    hears(false, cx);
    refused_to(&link, &client, cx);
    assert_eq!(asked.try_iter().count(), 0, "the link has ended");
    assert_eq!(screen(&session, cx), shown);
    crate::contract::testing::reads_only_for_test(false);
    crate::contract::testing::floats_for_test(true);
}

#[gpui_kit::test]
fn a_client_that_outlives_its_session_goes_on_any_thread(cx: &mut TestAppContext) {
    let (session, seat, client) = handed(cx);
    cx.update(|_| drop(session));
    cx.run_until_parked();
    let elsewhere = std::thread::spawn(move || drop((seat, client)));
    assert!(elsewhere.join().is_ok());
}

#[gpui_kit::test]
async fn an_identity_updated_under_the_account_step_is_asked_of_codes_again(
    cx: &mut TestAppContext,
) {
    use super::slice::on_runtime;
    use commonware_cryptography::{Signer as _, ed25519};
    use futures::StreamExt as _;
    cx.executor().allow_parking();
    WATCHED.with(|watched| watched.borrow_mut().clear());
    let node = on_runtime(tokio::net::TcpListener::bind("127.0.0.1:0"));
    let node = node.await.unwrap();
    let origin = format!("http://{}", node.local_addr().unwrap());
    let session = cx.update(session);
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    let (source, _) = source(|_| {
        Ok(NodeStatus {
            roles: abi::Roles::from_iter([(abi::role::PROGRAMS, "programs")]),
            ..testnet(7)
        })
    });
    session.update(cx, |session, cx| {
        session.watching_with(crate::backend::rpc_client(ORIGIN), watched);
        session.seed_connected(on_node(), source, cx);
        session.ask_status(cx);
    });
    let seat = account.update(cx, |account, cx| {
        account.seed_network(&origin, "session-test", "");
        let identity = abi::Roles::from_iter([(abi::role::IDENTITY, "identity")]);
        let client = account.client();
        client.heard_roles(&identity);
        client.heard(noded_client::wire::Tip {
            height: 7,
            id: [3; 32],
        });
        account.codes_taken(Err(noded_client::join::Unjoined::BeforeCodes), cx);
        account.seat().clone()
    });
    let key = ed25519::PrivateKey::from_seed(41);
    seat.seat_key(std::sync::Arc::new(key)).await;
    cx.run_until_parked();
    let (told, mut takes) = futures::channel::mpsc::unbounded();
    let _observing = cx.update(|cx| {
        cx.observe(&account, move |account, cx| {
            if !account.read(cx).get().before_codes {
                let _ = told.unbounded_send(());
            }
        })
    });
    written("programs");
    on_runtime(a_query_answered(&node, &identity::Reply::Asking(None))).await;
    assert_eq!(takes.next().await, Some(()), "it still offers no code");
}

pub(super) fn on_no_account_where_people_come_by_invite(asked: &[u8]) -> Vec<u8> {
    use abi::carrier::{Answer, PROGRAM, valset};
    use abi::kernel::validators::QueryPolicy;
    let of_the_carrier = |part: &[u8]| part == PROGRAM.as_bytes();
    match asked.windows(PROGRAM.len()).any(of_the_carrier) {
        true => {
            let closed = valset::Answer::QueryPolicy(QueryPolicy::Closed);
            abi::encode(&Answer::Valset(closed))
        }
        false => abi::encode(&identity::Reply::Number(None)),
    }
}

pub(super) async fn a_key_opened_at(
    origin: &str,
    holds: Option<(u64, String)>,
    account: &Entity<super::Account>,
    cx: &mut TestAppContext,
) {
    use commonware_cryptography::{Signer as _, ed25519};
    let seat = account.update(cx, |account, _| {
        let client = crate::backend::address_client(origin);
        client.heard_roles(&abi::Roles::from_iter([(abi::role::IDENTITY, "identity")]));
        client.heard(noded_client::wire::Tip {
            height: 7,
            id: [3; 32],
        });
        account.seed_client(client, "session-test", "");
        account.seat().clone()
    });
    let key = ed25519::PrivateKey::from_seed(41);
    seat.seat_key(std::sync::Arc::new(key)).await;
    let opened = AccountState {
        key: seat.key_seat(),
        account: holds.map(Some),
        ..AccountState::default()
    };
    account.update(cx, |account, cx| account.seed(opened, None, None, cx));
}

#[gpui_kit::test]
async fn the_account_step_comes_up_saying_that_people_come_by_invite(cx: &mut TestAppContext) {
    use super::slice::on_runtime;
    use futures::StreamExt as _;
    cx.executor().allow_parking();
    let node = on_runtime(tokio::net::TcpListener::bind("127.0.0.1:0"));
    let node = node.await.unwrap();
    let origin = format!("http://{}", node.local_addr().unwrap());
    let session = cx.update(session);
    let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
    a_key_opened_at(&origin, None, &account, cx).await;
    screen.update(cx, |screen, cx| {
        screen.set(Screen::Unlock { awaiting: true }, cx)
    });
    let (came_up, mut steps) = futures::channel::mpsc::unbounded();
    let asks = account.clone();
    let _observing = cx.update(|cx| {
        cx.observe(&screen, move |screen, cx| {
            if matches!(screen.read(cx).get(), Screen::Account { .. }) {
                let _ = came_up.unbounded_send(asks.read(cx).get().uninvited);
            }
        })
    });
    account.update(cx, |account, cx| account.resolve(cx));
    on_runtime(async move {
        for _ in 0..3 {
            a_query_answered_by(&node, on_no_account_where_people_come_by_invite).await;
        }
    })
    .await;
    let knew = steps.next().await;
    assert_eq!(knew, Some(true), "it offered a name to a new account first");
}

#[gpui_kit::test]
async fn an_account_made_after_the_question_outlives_the_answer_that_there_was_none(
    cx: &mut TestAppContext,
) {
    use super::slice::on_runtime;
    use futures::StreamExt as _;
    cx.executor().allow_parking();
    let node = on_runtime(tokio::net::TcpListener::bind("127.0.0.1:0"));
    let node = node.await.unwrap();
    let origin = format!("http://{}", node.local_addr().unwrap());
    let session = cx.update(session);
    let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
    a_key_opened_at(&origin, None, &account, cx).await;
    screen.update(cx, |screen, cx| {
        let step = AccountStep::Name;
        screen.set(Screen::Account { step }, cx)
    });
    let mina = || (4, "mina".to_owned());
    account.update(cx, |account, cx| {
        account.resolve(cx);
        account.account_created(Ok(mina()), cx)
    });
    let (told, mut landed) = futures::channel::mpsc::unbounded();
    let _observing = cx.update(|cx| {
        cx.observe(&account, move |account, cx| {
            if account.read(cx).get().uninvited {
                let _ = told.unbounded_send(());
            }
        })
    });
    on_runtime(async move {
        for _ in 0..3 {
            a_query_answered_by(&node, on_no_account_where_people_come_by_invite).await;
        }
    })
    .await;
    assert_eq!(landed.next().await, Some(()));
    assert!(on_desk(screen.read_with(cx, |screen, _| *screen.get())));
    let held = account.read_with(cx, |account, _| account.get().account.clone());
    assert_eq!(held, Some(Some(mina())));
}

#[gpui_kit::test]
async fn a_device_whose_key_left_its_account_shows_that_it_is_signed_out(cx: &mut TestAppContext) {
    use super::slice::on_runtime;
    use futures::StreamExt as _;
    cx.executor().allow_parking();
    WATCHED.with(|watched| watched.borrow_mut().clear());
    let node = on_runtime(tokio::net::TcpListener::bind("127.0.0.1:0"));
    let node = node.await.unwrap();
    let origin = format!("http://{}", node.local_addr().unwrap());
    let session = cx.update(session);
    let (_, account, screen) = session.read_with(cx, |session, _| session.parts());
    let (source, _) = source(|_| {
        Ok(NodeStatus {
            roles: abi::Roles::from_iter([
                (abi::role::PROGRAMS, "programs"),
                (abi::role::IDENTITY, "identity"),
            ]),
            ..testnet(7)
        })
    });
    session.update(cx, |session, cx| {
        session.watching_with(crate::backend::rpc_client(ORIGIN), watched);
        session.seed_connected(on_node(), source, cx);
        session.ask_status(cx);
    });
    cx.run_until_parked();
    a_key_opened_at(&origin, Some((4, "mina".to_owned())), &account, cx).await;
    screen.update(cx, |screen, cx| screen.set(Screen::Desk, cx));
    cx.run_until_parked();
    let (told, mut said) = futures::channel::mpsc::unbounded();
    let _telling = cx.update(|cx| {
        cx.subscribe(&account, move |_, event: &super::AccountEvent, _| {
            if let super::AccountEvent::Done(words) = event {
                let _ = told.unbounded_send(words.said(Tongue::ENGLISH).to_string());
            }
        })
    });
    assert!(watching().contains(&("identity".to_owned(), true)));
    WATCHED.with(|watched| watched.borrow_mut().clear());
    cx.run_until_parked();
    on_runtime(async move {
        a_query_answered(&node, &identity::Reply::Number(None)).await;
        a_query_answered(&node, &identity::Reply::Account(None)).await;
        for _ in 0..2 {
            a_query_answered_by(&node, on_no_account_where_people_come_by_invite).await;
        }
    })
    .await;
    let words = said.next().await;
    let signed_out = "This device is signed out of session-test.";
    assert_eq!(words.as_deref(), Some(signed_out));
    let named = Screen::Account {
        step: AccountStep::Name,
    };
    assert_eq!(screen.read_with(cx, |screen, _| *screen.get()), named);
    assert_eq!(
        account.read_with(cx, |account, _| account.get().number()),
        None
    );
}

pub(super) fn written(program: &str) {
    WATCHED.with(|watched| {
        let watched = watched.borrow();
        let open = watched
            .iter()
            .rev()
            .find(|(name, tell)| name == program && !tell.is_closed());
        if let Some((_, tell)) = open {
            let _ = tell.try_send(());
        }
    });
}

#[gpui_kit::test]
fn a_heads_socket_that_ends_reads_the_node_lost_until_retry_opens_it_again(
    cx: &mut TestAppContext,
) {
    let (session, asked, heads) = following(|_| Ok(testnet(8)), cx);
    heads.send(7);
    cx.run_until_parked();
    assert_eq!(height(&session, cx), 7, "a head moved no height");
    assert_eq!(state(&session, cx).link, Link::Connected);
    heads.cut();
    cx.run_until_parked();
    assert_eq!(
        state(&session, cx).link,
        Link::Disconnected(phrase!(it_stopped_answering)),
        "a socket that ended is not reached for again until Retry"
    );
    assert_eq!(asked.get(), 0, "the loss asked a status");
    session.update(cx, |session, cx| session.poll_now(cx));
    assert_eq!(
        state(&session, cx).link,
        Link::Away(Silence::Unexplained),
        "the press reaches for the node, and the link still says it does not"
    );
    cx.run_until_parked();
    assert_eq!(asked.get(), 1, "Retry asked no status");
    assert_eq!(
        heads.opens(),
        2,
        "Retry did not open the heads socket again"
    );
    heads.send(9);
    cx.run_until_parked();
    let back = state(&session, cx);
    assert!(back.connected && back.link == Link::Connected, "{back:?}");
    assert_eq!(height(&session, cx), 9);
}

#[gpui_kit::test]
fn a_status_that_fails_while_heads_arrive_leaves_the_node_answering(cx: &mut TestAppContext) {
    let (session, _, heads) = following(
        |_| {
            Err(noded_client::Error::Unreachable(noded_client::words::own(
                "slow",
            )))
        },
        cx,
    );
    for at in [7, 8] {
        heads.send(at);
        cx.run_until_parked();
    }
    assert!(
        state(&session, cx).link == Link::Connected,
        "a status read judged the node lost while its heads came"
    );
    assert_eq!(height(&session, cx), 8);
}

#[gpui_kit::test]
fn a_restart_reads_reconnecting_until_an_ask_is_refused_and_then_since_when(
    cx: &mut TestAppContext,
) {
    let (session, _, heads) = following(|_| Ok(testnet(7)), cx);
    heads.send(7);
    cx.run_until_parked();
    let refusals = [
        noded_client::Error::Unreachable(noded_client::words::own("connection refused")),
        noded_client::Error::NotANode { status: 502 },
        noded_client::Error::NotANode { status: 403 },
        noded_client::Error::Failed {
            status: 403,
            sentence: "forbidden".into(),
        },
    ];
    for refusal in refusals {
        let said = refusal.to_string();
        heads.fail(noded_client::Error::Transport(noded_client::words::own(
            "the heads socket closed",
        )));
        cx.run_until_parked();
        let link = state(&session, cx).link;
        assert_eq!(link, Link::Away(Silence::Unexplained), "before {said}");
        heads.fail(refusal);
        cx.run_until_parked();
        let link = state(&session, cx).link;
        let is_unanswered = matches!(link, Link::Away(Silence::Unanswered(_)));
        assert!(is_unanswered, "{said}: {link:?}");
        heads.send(8);
        cx.run_until_parked();
        assert_eq!(
            state(&session, cx).link,
            Link::Connected,
            "a head after {said}"
        );
    }
}

#[gpui_kit::test]
fn a_node_that_refuses_this_app_or_a_device_offline_is_lost_and_says_why(cx: &mut TestAppContext) {
    let (session, _, heads) = following(|_| Ok(testnet(7)), cx);
    heads.send(7);
    cx.run_until_parked();
    heads.fail(noded_client::Error::Refused(abi::Refusal::new(
        abi::reason::UNAUTHORIZED,
        "this network reads for its members alone",
    )));
    cx.run_until_parked();
    assert_eq!(
        state(&session, cx).link,
        Link::Disconnected(noded_client::words::refused(
            "this network reads for its members alone"
        ))
    );
    heads.send(8);
    cx.run_until_parked();
    assert_eq!(state(&session, cx).link, Link::Connected);
    heads.fail(noded_client::Error::Offline(noded_client::words::own(
        "dns error",
    )));
    cx.run_until_parked();
    let offline = state(&session, cx).link;
    let without_a_network = Link::Away(Silence::Offline);
    assert_eq!(offline, without_a_network, "it is reached for again");
    let why = phrase!(this_device_is_offline);
    assert_eq!(offline.lost(), Some(why));
    assert!(
        state(&session, cx).connected,
        "offline left the network in hand"
    );
    heads.cut();
    cx.run_until_parked();
    assert_eq!(
        state(&session, cx).link,
        Link::Disconnected(phrase!(this_device_is_offline)),
        "its end lost why"
    );
}

#[cfg(feature = "reach")]
fn stopped_at(step: ducktape_reach::Unmet) -> crate::backend::reach::Reaching {
    crate::backend::reach::Reaching::Unmet(vec![("meet.example:9100".to_owned(), step)])
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn why_a_node_is_silent_is_read_off_the_way_to_it_and_stands_while_it_is_tried_again(
    cx: &mut TestAppContext,
) {
    use crate::backend::reach::Reaching;
    use ducktape_reach::Unmet;
    let (session, _, heads) = following(|_| Ok(testnet(7)), cx);
    heads.send(7);
    cx.run_until_parked();
    let moves = |now: Reaching, cx: &mut TestAppContext| {
        session.update(cx, |session, cx| session.direct_moved(&now, cx));
        state(&session, cx).link
    };
    let missed = |error: noded_client::Error, cx: &mut TestAppContext| {
        heads.fail(error);
        cx.run_until_parked();
        state(&session, cx).link
    };
    let silent = || noded_client::Error::Unreachable(own("no way opened"));
    let shut = || stopped_at(Unmet::Undialed { inside: false });
    let barred = Link::Away(Silence::Barred);
    assert_eq!(moves(shut(), cx), Link::Connected, "it answers another way");
    assert_eq!(missed(silent(), cx), barred);
    assert_eq!(moves(Reaching::Seeking, cx), barred, "the words flicker");
    assert_eq!(missed(silent(), cx), barred);
    let unlisted = Link::Away(Silence::Unlisted);
    assert_eq!(moves(stopped_at(Unmet::Unreached), cx), unlisted);
    let offline = || noded_client::Error::Offline(own("no route"));
    assert_eq!(missed(offline(), cx), Link::Away(Silence::Offline));
    let absent = moves(stopped_at(Unmet::Unlinked), cx);
    assert_eq!(absent, Link::Away(Silence::Offline), "it is this device");
    let absent = missed(silent(), cx);
    let since = |link: &Link| match link.silence() {
        Some(Silence::Absent { answered }) => answered.clone(),
        other => panic!("{other:?}"),
    };
    assert!(since(&absent).is_some(), "it answered in this run");
    let told = |cx: &mut TestAppContext| {
        let network = session.read_with(cx, |session, _| session.network().clone());
        let says = network.away.borrow().clone();
        says.map(|says| says(Tongue::ENGLISH))
    };
    let said = absent.away(&state(&session, cx).network, Tongue::ENGLISH);
    assert_eq!(told(cx), Some(said), "its views hear the same words");
    heads.send(8);
    cx.run_until_parked();
    assert_eq!(state(&session, cx).link, Link::Connected);
    assert_eq!(told(cx), None);
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn a_look_up_made_while_offline_explains_nothing_once_the_device_is_back(cx: &mut TestAppContext) {
    use crate::backend::reach::Reaching;
    use ducktape_reach::Unmet;
    type Failure = fn() -> noded_client::Error;
    let failure: Rc<Cell<Option<Failure>>> = Rc::default();
    let fails = failure.clone();
    let answer = move |_| {
        fails
            .get()
            .map_or_else(|| Ok(testnet(7)), |error| Err(error()))
    };
    let (session, _, heads) = following(answer, cx);
    let looked_for = Rc::new(Cell::new(0));
    let looks = looked_for.clone();
    session.update(cx, |session, _| {
        session.links_looked_for_through(move || looks.set(looks.get() + 1));
    });
    heads.send(7);
    let missed = |error: Failure, cx: &mut TestAppContext| {
        failure.set(Some(error));
        heads.fail(error());
        cx.run_until_parked();
        state(&session, cx).link
    };
    let moves = |now: Reaching, cx: &mut TestAppContext| {
        session.update(cx, |session, cx| session.direct_moved(&now, cx));
        state(&session, cx).link
    };
    let retried = |cx: &mut TestAppContext| {
        session.update(cx, |session, cx| session.poll_now(cx));
        let at_once = state(&session, cx).link;
        cx.run_until_parked();
        [at_once, state(&session, cx).link]
    };
    let no_route = || noded_client::Error::Offline(own("no route"));
    let silent = || noded_client::Error::Unreachable(own("no way opened"));
    let offline = || Link::Away(Silence::Offline);
    let unexplained = || Link::Away(Silence::Unexplained);
    assert_eq!(missed(no_route, cx), offline());
    assert_eq!(moves(Reaching::Offline, cx), offline());
    assert_eq!(retried(cx), [offline(), offline()]);
    assert_eq!(looked_for.get(), 0, "looked for with no way out");
    assert_eq!(missed(silent, cx), unexplained());
    assert_eq!(looked_for.get(), 1, "the way is not looked for anew");
    assert_eq!(retried(cx), [unexplained(), unexplained()]);
    assert_eq!(looked_for.get(), 1, "the look-up under way is dropped");
    assert_eq!(moves(Reaching::Seeking, cx), unexplained());
    let unlisted = moves(stopped_at(Unmet::Unreached), cx);
    assert_eq!(unlisted, Link::Away(Silence::Unlisted));
}

#[cfg(feature = "reach")]
#[gpui_kit::test]
fn when_a_node_last_answered_is_known_to_the_next_run_and_unsaid_after_a_crash(
    cx: &mut TestAppContext,
) {
    use ducktape_reach::Unmet;
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:13";
    saved(SAVED, true, [0; 32]);
    let run = |answers: bool, cx: &mut TestAppContext| {
        let session = cx.update(session);
        let (source, _) = source(move |_| match answers {
            true => Ok(status(7)),
            false => Err(noded_client::Error::Unreachable(own("no way opened"))),
        });
        let (fed, heads) = heads();
        session.update(cx, |session, cx| {
            session.heads_through(fed);
            session.connect_through(SAVED.into(), source, cx)
        });
        cx.run_until_parked();
        (session, heads)
    };
    let since = |session: &Entity<Session>, cx: &mut TestAppContext| {
        let unanswered = last_reply(session, cx).map(|last| last.at);
        let gone = stopped_at(Unmet::Unlinked);
        session.update(cx, |session, cx| session.direct_moved(&gone, cx));
        let absent = match state(session, cx).link {
            Link::Away(Silence::Absent { answered }) => answered.map(|last| last.at),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            unanswered, absent,
            "said only once the look-up found nothing"
        );
        absent
    };
    let (never, _heads) = run(false, cx);
    assert_eq!(since(&never, cx), None, "it never answered this device");
    let (left, _heads) = run(true, cx);
    let (after_a_crash, _heads) = run(false, cx);
    assert_eq!(since(&after_a_crash, cx), None, "an older time was said");
    left.update(cx, |session, cx| session.keeps_when_it_answered(cx));
    let heard = chain(&left, cx).read_with(cx, |chain, _| chain.heard);
    let (next, _heads) = run(false, cx);
    assert_eq!(since(&next, cx), Some(heard));
}

#[gpui_kit::test]
fn a_key_no_window_attends_opens_only_once_one_does(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    const SAVED: &str = "http://127.0.0.1:4401";
    saved(SAVED, true, [0; 32]);
    let session = cx.update(session);
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    account.update(cx, |account, _| account.leave_unattended());
    let (source, _) = source(|_| Ok(status(7)));
    session.update(cx, |session, cx| {
        session.connect_through(SAVED.into(), source, cx)
    });
    cx.run_until_parked();
    let seat = account.read_with(cx, |account, _| account.seat().clone());
    assert_eq!(
        seat.key_seat(),
        crate::backend::KeySeat::Closed,
        "a key nobody was asked for opened as its network connected"
    );
    account.update(cx, |account, cx| account.attend(cx));
    cx.run_until_parked();
    assert!(
        seat.seated(),
        "the key did not open once a window showed its network"
    );
}
