//! A link opened on a phone, and the network it opens on: the first one reached, the next one after
//! one was left, or another one this phone keeps.
use super::*;
use ducktape_host::backend::{NodeStatus, RecentEndpoint};
use ducktape_host::session::tests::{source, status};
use join::tests::until;

const NODE: &str = "http://127.0.0.1:2";

fn genesis_of(network: &str) -> [u8; 32] {
    [network.len() as u8; 32]
}

fn chain_of(network: &str) -> String {
    let chain = ducklink::ChainId::of(network, &genesis_of(network));
    chain.expect("a chain id").to_string()
}

fn keeps(shared: &Shared, network: &str, node: &str, cx: &mut VisualTestContext) {
    let kept = RecentEndpoint {
        url: node.into(),
        network: network.into(),
        genesis: Some(genesis_of(network)),
        ..RecentEndpoint::default()
    };
    (shared.known).update(cx, |known, cx| known.note(kept, None, cx));
}

fn opens(root: &Entity<Root>, chain: &str, cx: &mut VisualTestContext) {
    let link = ducklink::mint(chain, PROGRAM, &["room"]).expect("a link");
    root.update(cx, |root, cx| root.take_link(link, cx));
    run_out(cx);
}

fn reaches(network: &'static str, node: &str, cx: &mut VisualTestContext) -> Shared {
    let in_hand =
        |cx: &mut VisualTestContext| cx.update(|_, cx| cx.global::<Phone>().shared.clone());
    let (answers, _) = source(move |_| {
        Ok(NodeStatus {
            network: network.into(),
            genesis: genesis_of(network),
            ..status(1)
        })
    });
    in_hand(cx).session.update(cx, |session, cx| {
        session.connect_through(node.into(), answers, cx)
    });
    let chain = chain_of(network);
    until(cx, |cx| {
        (in_hand(cx).session).read_with(cx, |session, _| {
            let state = session.get();
            (state.chain == chain) & (state.connected_rpc == node)
        })
    });
    in_hand(cx)
}

fn lists_its_programs(shared: &Shared, cx: &mut VisualTestContext) {
    ducktape_host::runtime::seat_for_test(&shared.net.network, PROGRAM, 320);
    shared.rail.update(cx, |rail, cx| {
        rail.read_off(Roster::listing(&[PROGRAM]), cx)
    });
    run_out(cx);
}

#[gpui_kit::test]
fn a_link_opened_before_the_first_network_is_reached_opens_once_the_account_is_made(
    cx: &mut TestAppContext,
) {
    let kept = tempfile::tempdir().expect("a folder");
    let (root, _, window) = on_no_network(kept.path(), cx);
    let cx = &mut VisualTestContext::from_window(window, cx);
    opens(&root, &chain_of("testkit"), cx);

    let shared = reaches("testkit", NODE, cx);
    lists_its_programs(&shared, cx);
    let screen = shared.screen.read_with(cx, |screen, _| *screen.get());
    assert!(
        join::step(screen).is_some(),
        "no account was made and {screen:?} is up"
    );

    shared
        .screen
        .update(cx, |screen, cx| screen.set(Screen::Desk, cx));
    run_out(cx);
    let stack = root.read_with(cx, |root, _| root.stack.clone());
    assert_eq!(
        top(&stack, cx),
        Some(PROGRAM),
        "the link was forgotten on the way to the account"
    );
}

#[gpui_kit::test]
fn a_link_opened_after_a_network_was_left_opens_on_the_next_one(cx: &mut TestAppContext) {
    let kept = tempfile::tempdir().expect("a folder");
    let (root, left, window) = on_testkit(kept.path(), NODE, "http://127.0.0.1:4", cx);
    let cx = &mut VisualTestContext::from_window(window, cx);
    (left.session).update(cx, |session, cx| session.disconnect(cx));
    run_out(cx);
    opens(&root, &chain_of("next"), cx);

    let next = reaches("next", "http://127.0.0.1:5", cx);
    assert_ne!(next.session, left.session, "one session held two networks");
    lists_its_programs(&next, cx);
    let stack = root.read_with(cx, |root, _| root.stack.clone());
    assert_eq!(
        top(&stack, cx),
        Some(PROGRAM),
        "the link was forgotten on the way to its network"
    );
}

#[gpui_kit::test]
fn another_listed_networks_link_switches_to_it_and_opens_there(cx: &mut TestAppContext) {
    const HERE: &str = "http://127.0.0.1:1";
    let kept = tempfile::tempdir().expect("a folder");
    let (root, on_none, window) = on_no_network(kept.path(), cx);
    let cx = &mut VisualTestContext::from_window(window, cx);
    let reaching = |shared: &Shared, cx: &mut VisualTestContext| {
        (shared.session).read_with(cx, |session, _| session.get().reaching.clone())
    };
    keeps(&on_none, "testkit", NODE, cx);
    (on_none.session).update(cx, |session, cx| session.connect(HERE.into(), cx));
    opens(&root, &chain_of("testkit"), cx);
    assert_eq!(
        reaching(&on_none, cx),
        HERE,
        "a switch before home was known"
    );

    let home = reaches("home", HERE, cx);
    lists_its_programs(&home, cx);
    assert_eq!(
        reaching(&home, cx),
        NODE,
        "the link did not switch to its network"
    );
    assert!(root.read_with(cx, |root, _| root.alert.is_none()));
    let stack = root.read_with(cx, |root, _| root.stack.clone());
    assert_eq!(top(&stack, cx), None, "the link opened on home");

    let there = reaches("testkit", NODE, cx);
    assert_ne!(there.session, home.session, "one session held two networks");
    run_out(cx);
    assert_eq!(
        top(&stack, cx),
        None,
        "the link opened before testkit listed"
    );
    lists_its_programs(&there, cx);
    assert_eq!(
        top(&stack, cx),
        Some(PROGRAM),
        "the link did not open on testkit"
    );

    (there.screen).update(cx, |screen, cx| screen.set(Screen::Desk, cx));
    run_out(cx);
    let far = chain_of("far");
    let by_its_link = ducktape_host::backend::bare_link(&far.parse().expect("a chain id"));
    opens(&root, &far, cx);
    assert_eq!(sheet_up(&root, cx), (Some(Sheet::Switch), false));
    assert!(root.read_with(cx, |root, _| root.alert.is_none()));
    assert_eq!(
        reaching(&there, cx),
        by_its_link.expect("a link").node,
        "a network this phone keeps nothing of was not looked up by its link"
    );
}

#[gpui_kit::test]
fn a_link_waits_while_its_network_is_tried_again(cx: &mut TestAppContext) {
    let kept = tempfile::tempdir().expect("a folder");
    let (root, shared, window) = on_no_network(kept.path(), cx);
    let cx = &mut VisualTestContext::from_window(window, cx);
    opens(&root, &chain_of("testkit"), cx);
    let reaching = (shared.session).read_with(cx, |session, _| session.get().reaching.clone());
    (shared.session).update(cx, |_, cx| {
        cx.emit(SessionEvent::NotReached {
            origin: reaching,
            said: ducktape_host::locale::Phrase::as_is("testkit's computer is asleep"),
        })
    });
    run_out(cx);

    let there = reaches("testkit", NODE, cx);
    lists_its_programs(&there, cx);
    (there.screen).update(cx, |screen, cx| screen.set(Screen::Desk, cx));
    run_out(cx);
    let stack = root.read_with(cx, |root, _| root.stack.clone());
    assert_eq!(top(&stack, cx), Some(PROGRAM));
}

#[gpui_kit::test]
fn a_tapped_switch_that_does_not_land_leaves_nothing_behind(cx: &mut TestAppContext) {
    const MINE: &str = "http://127.0.0.1:3";
    const FAR: &str = "http://127.0.0.1:4";
    let kept = tempfile::tempdir().expect("a folder");
    let (root, _, window) = on_no_network(kept.path(), cx);
    let cx = &mut VisualTestContext::from_window(window, cx);
    let switching =
        |cx: &mut VisualTestContext| root.read_with(cx, |root, _| root.switching.is_some());
    let alert = |cx: &mut VisualTestContext| root.read_with(cx, |root, _| root.alert.clone());
    let testkit = reaches("testkit", NODE, cx);
    lists_its_programs(&testkit, cx);

    keeps(&testkit, "far", NODE, cx);
    opens(&root, &chain_of("far"), cx);
    assert!(!switching(cx), "a switch the session never started waits");
    assert_eq!(
        alert(cx).map(|(title, _)| english(title)),
        Some("Another workspace".to_owned()),
        "the tap was not said"
    );
    root.update(cx, |root, _| root.alert = None);

    keeps(&testkit, "testkit", NODE, cx);
    keeps(&testkit, "far", FAR, cx);
    opens(&root, &chain_of("far"), cx);
    assert!(switching(cx), "the tap did not switch");
    let still_testkit = reaches("testkit", MINE, cx);
    assert_eq!(still_testkit.session, testkit.session);
    assert_eq!(
        alert(cx),
        None,
        "the reader's own switch raised the tap's alert"
    );
    assert!(
        !switching(cx),
        "the reader's own switch left the tap's waiting"
    );

    opens(&root, &chain_of("far"), cx);
    assert!(switching(cx), "the tap did not switch");
    (testkit.session).update(cx, |session, cx| session.disconnect(cx));
    assert!(!switching(cx), "a disconnect left the tap's switch waiting");
    let far = reaches("far", FAR, cx);
    lists_its_programs(&far, cx);
    let stack = root.read_with(cx, |root, _| root.stack.clone());
    assert_eq!(top(&stack, cx), None, "an old link opened");
    assert_eq!(alert(cx), None);
}
