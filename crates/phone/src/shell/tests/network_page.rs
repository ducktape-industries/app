//! Settings' Networks and a network's page, each reached by its press: where a row leads, where a switch stands and
//! why it did not land, a node's menu, and what forgetting leaves.
use super::names::is_drawn;
use super::*;
use ducktape_host::backend::RecentEndpoint;
use ducktape_host::session::tests::source;
use ducktape_host::session::{Direct, Link, SessionState, Silence, StatusSource};
use futures::FutureExt as _;
use join::tests::until;
use noded_client::wire::{HaloDoor, OnRouter};
use std::cell::RefCell;

const NORTH: &str = "http://127.0.0.1:1";
const OTHER_NORTH: &str = "http://127.0.0.1:2";
const SOUTH: &str = "http://127.0.0.1:3";
const NORTH_ROW: &str = "network/node/http://127.0.0.1:1";
const OTHER_NORTH_ROW: &str = "network/node/http://127.0.0.1:2";
const SOUTHS: &str = "account/network/0";
const NORTHS: &str = "account/network/1";

fn on_north(cx: &mut TestAppContext) -> (Entity<Root>, Shared, &mut VisualTestContext) {
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let node = |url: &str, network: &str, genesis| RecentEndpoint {
        network: network.into(),
        url: url.into(),
        genesis: Some([genesis; 32]),
        ..Default::default()
    };
    shared.known.update(cx, |known, cx| {
        for node in [
            node(SOUTH, "south", 2),
            node(OTHER_NORTH, "north", 1),
            node(NORTH, "north", 1),
        ] {
            known.note(node, None, cx);
        }
    });
    let connected = SessionState {
        connected: true,
        connected_rpc: NORTH.into(),
        network: "north".into(),
        ..SessionState::default()
    };
    let session = shared.session.clone();
    session.update(cx, |session, cx| session.seed(connected, cx));
    click("tab/account", cx);
    (root, shared, cx)
}

fn page(root: &Entity<Root>, cx: &mut VisualTestContext) -> Page {
    root.read_with(cx, |root, cx| root.page(cx))
}

fn session(shared: &Shared, cx: &mut VisualTestContext) -> SessionState {
    shared.session.read_with(cx, |it, _| it.get().clone())
}

fn nodes(shared: &Shared, cx: &mut VisualTestContext) -> Vec<String> {
    let recent = shared.known.read_with(cx, |known, _| known.get().recent());
    recent.into_iter().map(|node| node.url).collect()
}

fn drawn(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(id).is_some()
}

fn aligned(rows: &[&'static str], cx: &mut VisualTestContext) {
    let lefts: Vec<_> = rows
        .iter()
        .map(|id| (*id, cx.debug_bounds(id).expect(id).left()))
        .collect();
    let together = lefts.iter().all(|(_, left)| *left == lefts[0].1);
    assert!(together, "{lefts:?}");
}

#[gpui_kit::test]
fn the_list_holds_networks_alone_and_a_row_opens_its_page_moving_nothing(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_north(cx);
    aligned(
        &[
            "account/network/0/title",
            "account/network/1/title",
            "account/add-network/title",
        ],
        cx,
    );
    for id in ["network/verification", "network/forget", NORTH_ROW] {
        assert!(!drawn(id, cx), "{id} among the networks");
    }
    click(SOUTHS, cx);
    assert!(matches!(page(&root, cx), Page::Network(_)));
    assert!(drawn("network/switch", cx) && drawn("network/forget", cx));
    assert!(!drawn("network/verification", cx), "a network not in hand");
    let after = session(&shared, cx);
    assert!(!after.connecting, "a row switched");
    root.update(cx, |root, cx| root.back(cx));
    run_out(cx);
    assert_eq!(page(&root, cx), Page::Root(Tab::Account));
    click(NORTHS, cx);
    assert!(
        !drawn("network/switch", cx),
        "a switch to the network in hand"
    );
    aligned(
        &[
            "network/notifications/title",
            "network/verification/title",
            "network/node/http://127.0.0.1:1/title",
            "network/node/http://127.0.0.1:2/title",
            "network/forget/title",
        ],
        cx,
    );
}

#[gpui_kit::test]
fn a_press_copies_a_networks_link_where_other_devices_find_it_by_that(cx: &mut TestAppContext) {
    use ducktape_host::backend::{NetworkRecord, NodeRecord};
    use ducktape_host::session::KnownState;
    const BY_LINK: &str = "network/leads-there";
    let (_, shared, cx) = on_north(cx);
    click(NORTHS, cx);
    assert!(!drawn(BY_LINK, cx), "a link nothing leads by");

    let mut north = NetworkRecord {
        network: "north".into(),
        genesis: Some([1; 32]),
        nodes: vec![NodeRecord {
            url: NORTH.into(),
            ..NodeRecord::default()
        }],
        ..NetworkRecord::default()
    };
    north.by_link.every_app_finds = Some(true);
    let known = KnownState {
        networks: vec![north],
        ..KnownState::default()
    };
    (shared.known).update(cx, |it, cx| it.seed(known, cx));
    run_out(cx);
    click(BY_LINK, cx);
    let copied = cx.read_from_clipboard().and_then(|held| held.text());
    assert_eq!(copied.as_deref(), Some("duck://north-01010101"));
}

#[gpui_kit::test]
fn back_from_a_programs_row_pressed_on_the_page_returns_to_the_page(cx: &mut TestAppContext) {
    const VIEW: &str = "phone-network-rows";
    const ROW: &str = "program/phone-network-rows/settings";
    ducktape_host::contract::testing::touch_first_for_test(true);
    let (root, shared, cx) = on_north(cx);
    let menus = r#"[{"menu":"network","route":"settings","icon":"icons/bot.svg","name":"Network settings"}]"#;
    let says = [
        ("name", "Operations"),
        ("group", "Monitor"),
        ("menus", menus),
    ];
    ducktape_host::runtime::seat_saying_for_test(&shared.net.network, VIEW, &says);
    pages::lists(&shared, &[VIEW], cx);
    click(NORTHS, cx);
    let norths = page(&root, cx);
    assert!(matches!(norths, Page::Network(_)));
    for by_finger in [false, true] {
        click(ROW, cx);
        let Page::Program(VIEW, seat) = page(&root, cx) else {
            panic!("the row opened nothing");
        };
        let settings = Navigation::Visit(b"settings".to_vec());
        root.update(cx, |root, cx| root.navigated(seat, &settings, cx));
        run_out(cx);
        let under = root.read_with(cx, |root, cx| root.under(cx));
        assert_eq!(under, Some(norths), "what the finger uncovers");
        if by_finger {
            assert!(swipe_back_from_the_middle(&root, cx));
            let_go(&root, cx);
        } else {
            root.update(cx, |root, cx| root.back(cx));
        }
        run_out(cx);
        assert_eq!(page(&root, cx), norths, "by finger: {by_finger}");
    }
    root.update(cx, |root, cx| root.back(cx));
    run_out(cx);
    assert_eq!(page(&root, cx), Page::Root(Tab::Account));
    ducktape_host::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_opened_by_keys_begins_at_its_first_control(cx: &mut TestAppContext) {
    let (root, _, cx) = on_north(cx);
    cx.simulate_keystrokes("tab");
    frames(cx);
    told::tab_to("Button south", cx);
    told::press("enter", cx);
    run_out(cx);
    assert!(matches!(page(&root, cx), Page::Network(_)));
    cx.simulate_keystrokes("tab");
    frames(cx);
    assert_eq!(told::with_the_keys(cx), "Button Back");
}

#[gpui_kit::test]
fn a_switch_from_the_page_that_does_not_land_says_why_under_its_button(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_north(cx);
    click(SOUTHS, cx);
    click("network/switch", cx);
    assert_eq!(session(&shared, cx).reaching, SOUTH);
    let (silent, _) = source(|_| {
        Err(noded_client::Error::Unreachable(noded_client::words::own(
            "away",
        )))
    });
    shared.session.update(cx, |session, cx| {
        session.connect_through(SOUTH.into(), silent, cx)
    });
    until(cx, |cx| {
        root.read_with(cx, |root, _| root.unreached.is_some())
    });
    run_out(cx);
    assert!(drawn("network/unreached", cx));
    assert!(matches!(page(&root, cx), Page::Network(_)));
    let notice = english(
        shared
            .toast
            .read_with(cx, |toast, _| toast.standing().clone()),
    );
    assert_eq!(notice, "", "the failure was also said over the page");
    assert_eq!(session(&shared, cx).connected_rpc, NORTH);
    click("network/switch", cx);
    assert!(!drawn("network/unreached", cx), "a new try kept the last");
}

#[gpui_kit::test]
fn a_switch_whose_way_opens_late_is_taken_up_while_its_page_is_up_and_not_after(
    cx: &mut TestAppContext,
) {
    use ducktape_host::backend::reach::Reaching;
    let own = noded_client::words::own;
    let (root, shared, cx) = on_north(cx);
    let asks = |leaves: bool, cx: &mut VisualTestContext| {
        let (end, ended) = futures::channel::oneshot::channel::<()>();
        let (first, asked) = (RefCell::new(Some(ended)), Rc::new(Cell::new(0)));
        let count = asked.clone();
        let silent: StatusSource = Rc::new(move || {
            count.set(count.get() + 1);
            let first = first.borrow_mut().take();
            let unanswered = async move {
                if let Some(ended) = first {
                    ended.await.unwrap();
                }
                Err(noded_client::Error::Unreachable(own("no way opened")))
            };
            unanswered.boxed_local()
        });
        let moves = |now: Reaching, cx: &mut VisualTestContext| {
            (shared.session).update(cx, |session, cx| session.reach_moves(&now, cx));
            run_out(cx);
        };
        (shared.session).update(cx, |session, _| session.status_through(silent));
        click("network/switch", cx);
        assert!(!drawn("network/unreached", cx));
        moves(Reaching::Unstarted(own("no socket")), cx);
        let told = session(&shared, cx).connecting && drawn("network/unreached", cx);
        assert!(told, "what its reach says is not under the button");
        end.send(()).unwrap();
        until(cx, |cx| !session(&shared, cx).connecting);
        run_out(cx);
        assert!(drawn("network/unreached", cx));
        if leaves {
            root.update(cx, |root, cx| root.back(cx));
            run_out(cx);
        }
        moves(Reaching::Linked, cx);
        until(cx, |cx| !session(&shared, cx).connecting);
        asked.get()
    };
    click(SOUTHS, cx);
    assert_eq!(asks(false, cx), 2, "the way opened and nothing was asked");
    assert_eq!(asks(true, cx), 1, "a page left kept its attempt");
}

fn names(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(ducktape_host::render::draw_frame);
    let drawn = cx.update(|_, cx| ducktape_host::ax::natives::drawn(cx));
    let name = |it: &Rc<RefCell<ducktape_host::ax::natives::Drawn>>| {
        Some(it.borrow().native.label.as_ref()?.to_string())
    };
    drawn.iter().filter_map(name).collect()
}

#[gpui_kit::test]
fn a_node_only_access_info_leads_to_is_never_named_by_what_it_is_kept_under(
    cx: &mut TestAppContext,
) {
    const UNADDRESSED: &str = "https://ab.cd.invalid";
    cx.update(ducktape_host::ax::natives::serve);
    let (root, shared, cx) = on_north(cx);
    let node = RecentEndpoint {
        network: "south".into(),
        url: UNADDRESSED.into(),
        genesis: Some([2; 32]),
        ..Default::default()
    };
    (shared.known).update(cx, |known, cx| known.note(node, None, cx));
    run_out(cx);
    let hosts = ["account/network/0/host", "account/network/1/host"];
    assert_eq!(hosts.map(|id| drawn(id, cx)), [false, true]);
    let mut named = names(cx);
    click(SOUTHS, cx);
    named.extend(names(cx));
    click("network/switch", cx);
    assert_eq!(session(&shared, cx).reaching, UNADDRESSED);
    named.extend(names(cx));
    click("network/node/https://ab.cd.invalid", cx);
    assert_eq!(sheet_up(&root, cx).0, Some(Sheet::Node(UNADDRESSED)));
    named.extend(names(cx));
    let holds = |said: &str| named.iter().any(|name| name.contains(said));
    assert!(holds("Node reached by access info"), "{named:#?}");
    assert!(holds("Reaching south"), "{named:#?}");
    assert!(!holds("invalid"), "{named:#?}");
}

fn missed(node: &str, cx: &mut VisualTestContext) {
    let registrar = cx.update(|_, cx| cx.global::<Phone>().registrar.clone());
    registrar.update(cx, |registrar, cx| {
        registrar.missed_for_test(node);
        cx.notify();
    });
    run_out(cx);
}

#[gpui_kit::test]
fn a_network_whose_notices_may_not_come_says_so_in_its_row_and_on_its_page(
    cx: &mut TestAppContext,
) {
    let (_, _, cx) = on_north(cx);
    missed(SOUTH, cx);
    assert!(drawn("account/network/0/trouble", cx));
    assert!(!drawn("account/network/1/trouble", cx));
    click(SOUTHS, cx);
    assert!(drawn("network/notifications/wrong", cx));
}

#[gpui_kit::test]
fn a_node_not_in_use_is_switched_to_or_forgotten_from_its_menu(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_north(cx);
    click(NORTHS, cx);
    click(OTHER_NORTH_ROW, cx);
    assert_eq!(sheet_up(&root, cx), (Some(Sheet::Node(OTHER_NORTH)), false));
    click("node/switch", cx);
    assert_eq!(sheet_up(&root, cx).0, None);
    assert_eq!(session(&shared, cx).reaching, OTHER_NORTH);
    click(OTHER_NORTH_ROW, cx);
    click("node/forget", cx);
    assert_eq!(nodes(&shared, cx), [NORTH, SOUTH]);
    assert!(
        !session(&shared, cx).connecting,
        "a forgotten node is still reached for"
    );
    assert!(matches!(page(&root, cx), Page::Network(_)));
    assert!(!drawn(OTHER_NORTH_ROW, cx));
    click(NORTH_ROW, cx);
    assert_eq!(sheet_up(&root, cx).0, None, "a menu on the node in use");
}

#[gpui_kit::test]
fn what_a_program_puts_on_the_networks_page_and_by_its_node_opens_that_programs_page(
    cx: &mut TestAppContext,
) {
    const NODES: &str = "phone-network-page-nodes";
    const VOTES: &str = "phone-network-page-votes";
    const HERE: &str = "program/phone-network-page-nodes/here";
    const SETTINGS: &str = "program/phone-network-page-votes/";
    let (root, shared, cx) = on_north(cx);
    click(NORTHS, cx);
    assert!(!drawn(HERE, cx) && !drawn(SETTINGS, cx), "nothing runs yet");
    let here = r#"[{"menu":"node","route":"here","icon":"icons/a.svg","name":"This node…"}]"#;
    let settings = r#"[{"menu":"network","icon":"icons/a.svg","name":"Network settings"}]"#;
    for (program, menus) in [(NODES, here), (VOTES, settings)] {
        let says = [("menus", menus)];
        ducktape_host::runtime::seat_saying_for_test(&shared.net.network, program, &says);
    }
    pages::lists(&shared, &[NODES, VOTES], cx);
    let top = |id: &'static str, cx: &mut VisualTestContext| cx.debug_bounds(id).expect(id).top();
    assert!(top(SETTINGS, cx) < top(NORTH_ROW, cx) && top(NORTH_ROW, cx) < top(HERE, cx));
    click(HERE, cx);
    assert!(matches!(page(&root, cx), Page::Program(NODES, _)));
    root.update(cx, |root, cx| root.back(cx));
    run_out(cx);
    assert!(matches!(page(&root, cx), Page::Network(_)));
    click(SETTINGS, cx);
    assert!(matches!(page(&root, cx), Page::Program(VOTES, _)));
    root.update(cx, |root, cx| root.pick(Tab::Account, cx));
    run_out(cx);
    click(SOUTHS, cx);
    assert!(!drawn(HERE, cx) && !drawn(SETTINGS, cx), "another network");
}

#[gpui_kit::test]
fn the_node_in_use_says_how_this_phone_reaches_it_and_what_its_router_did(cx: &mut TestAppContext) {
    const UNADDRESSED: &str = "https://ab.cd.invalid";
    const LINK: &str = "network/link";
    const ROUTER: &str = "network/router";
    const BESIDE: &str = "network/beside";
    let (root, shared, cx) = on_north(cx);
    let node = RecentEndpoint {
        network: "north".into(),
        url: UNADDRESSED.into(),
        genesis: Some([1; 32]),
        ..Default::default()
    };
    (shared.known).update(cx, |known, cx| known.note(node, None, cx));
    let asked = Rc::new(Cell::new(0));
    let count = asked.clone();
    let door = move || {
        count.set(count.get() + 1);
        let router = OnRouter::Open { port: 40_001 };
        let door = HaloDoor {
            port: 50_060,
            router: abi::open::Open::of(&router),
            kept_from_beside: abi::open::Later(true),
        };
        async move { Ok(Some(door)) }.boxed_local()
    };
    (shared.session).update(cx, |session, _| session.door_through(door));
    let reached = |url: &str, direct: Option<Direct>, cx: &mut VisualTestContext| {
        let state = SessionState {
            connected_rpc: url.into(),
            direct,
            ..session(&shared, cx)
        };
        (shared.session).update(cx, |session, cx| session.seed(state, cx));
        run_out(cx);
        [LINK, ROUTER, BESIDE].map(|id| drawn(id, cx))
    };
    reached(UNADDRESSED, Some(Direct::Absent), cx);
    click(NORTHS, cx);
    let unheard = reached(UNADDRESSED, Some(Direct::Absent), cx);
    assert_eq!((unheard, asked.get()), ([true, false, false], 0));
    root.update(cx, |root, cx| root.back(cx));
    run_out(cx);
    reached(UNADDRESSED, Some(Direct::Open), cx);
    click(NORTHS, cx);
    until(cx, |cx| drawn(ROUTER, cx));
    assert_eq!(asked.get(), 1, "opening the page asks the node once");
    let gone = reached(UNADDRESSED, Some(Direct::Barred), cx);
    assert_eq!(gone, [true; 3], "what the node last said went with it");
    let none = reached(UNADDRESSED, None, cx);
    assert_eq!(none, [false; 3], "a node reached by no link of its own");
    let answers_at_its_address = reached(NORTH, Some(Direct::Barred), cx);
    assert_eq!(answers_at_its_address, [true, false, false]);
    assert_eq!(reached(NORTH, Some(Direct::Open), cx), [true, false, false]);
}

#[gpui_kit::test]
fn a_node_is_said_to_be_reached_at_its_address_only_while_it_answers_there(
    cx: &mut TestAppContext,
) {
    let (_, shared, cx) = on_north(cx);
    cx.update(|_, cx| ducktape_host::locale::choose(Some("en"), cx));
    click(NORTHS, cx);
    let titles = |link: Link, cx: &mut VisualTestContext| {
        let state = SessionState {
            link,
            direct: Some(Direct::Absent),
            ..session(&shared, cx)
        };
        (shared.session).update(cx, |session, cx| session.seed(state, cx));
        run_out(cx);
        ["Reached at its web address", "No link to the node"].map(|title| is_drawn(title, cx))
    };
    assert_eq!(titles(Link::Connected, cx), [true, false]);
    let asleep = Silence::Absent { answered: None };
    assert_eq!(titles(Link::Away(asleep), cx), [false, true]);
}

#[gpui_kit::test]
fn forgetting_another_network_goes_back_to_the_list_without_it(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_north(cx);
    click(SOUTHS, cx);
    click("network/forget", cx);
    click("forget/cancel", cx);
    assert_eq!(nodes(&shared, cx), [NORTH, OTHER_NORTH, SOUTH]);
    click("network/forget", cx);
    click("forget/yes", cx);
    assert_eq!(sheet_up(&root, cx).0, None);
    assert_eq!(page(&root, cx), Page::Root(Tab::Account));
    assert_eq!(nodes(&shared, cx), [NORTH, OTHER_NORTH]);
    assert!(session(&shared, cx).connected);
    assert!(drawn(SOUTHS, cx) && !drawn(NORTHS, cx));
}

#[gpui_kit::test]
fn forgetting_the_network_in_hand_leaves_for_an_empty_join(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_north(cx);
    click(NORTHS, cx);
    click("network/forget", cx);
    click("forget/yes", cx);
    assert_eq!(nodes(&shared, cx), [SOUTH]);
    assert!(!session(&shared, cx).connected);
    let screen = shared.screen.read_with(cx, |screen, _| *screen.get());
    assert_eq!(screen, Screen::Connect);
    let join = root.read_with(cx, |root, _| root.join.clone());
    let typed = join.read_with(cx, |join, cx| join.node.read(cx).value().to_string());
    assert_eq!(typed, "", "the address of the network forgotten");
    assert!(drawn("join/connect", cx));
}

#[gpui_kit::test]
fn recent_on_the_join_forgets_a_network_only_once_answered(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_north(cx);
    (shared.session).update(cx, |session, cx| session.disconnect(cx));
    run_out(cx);
    let known = nodes(&shared, cx);
    click("join/forget/0", cx);
    assert!(drawn("forget/yes", cx));
    root.update(cx, |root, cx| root.back(cx));
    run_out(cx);
    assert!(!drawn("forget/yes", cx), "Back left the question up");
    assert_eq!(nodes(&shared, cx), known);

    click("join/forget/0", cx);
    click("forget/yes", cx);
    assert_eq!(sheet_up(&root, cx).0, None);
    let left = ["join/forget/0", "join/forget/1"].map(|row| drawn(row, cx));
    assert_eq!(left, [true, false]);
    assert!(nodes(&shared, cx).len() < known.len());
}

#[gpui_kit::test]
fn the_question_over_the_join_takes_the_keys_and_escape_gives_them_back(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_north(cx);
    (shared.session).update(cx, |session, cx| session.disconnect(cx));
    run_out(cx);
    let known = nodes(&shared, cx);
    cx.simulate_keystrokes("tab");
    frames(cx);
    told::tab_to("Button Forget south", cx);
    told::press("enter", cx);
    run_out(cx);
    assert_eq!(told::with_the_keys(cx), "Dialog Forget south?");
    cx.simulate_keystrokes("escape");
    run_out(cx);
    assert_eq!(sheet_up(&root, cx).0, None);
    assert_eq!(told::with_the_keys(cx), "Button Forget south");
    assert_eq!(nodes(&shared, cx), known);
}
