use super::*;
use ducktape_av::{Scanned, Scanner};
use ducktape_host::session::{Link, SessionState, Silence};

const HERE: &str = "http://127.0.0.1:9";

fn invite() -> String {
    use commonware_cryptography::{Signer as _, ed25519::PrivateKey};
    use node_seal::reach::{Access, Coordinator, Pass};
    let node = PrivateKey::from_seed(41);
    let access = Access {
        node: node.public_key().as_ref().try_into().unwrap(),
        chain: "home".into(),
        coordinators: vec![Coordinator {
            key: [7; 32],
            at: "127.0.0.1:9".into(),
        }],
        sequence: 1,
    };
    let pass = Pass {
        signed: access.sign(&node),
        invite: Some([5; 32]),
    };
    pass.linked()
}

fn on_a_network(cx: &mut TestAppContext) -> (Entity<Root>, Shared, &mut VisualTestContext) {
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let here = SessionState {
        connected: true,
        connected_rpc: HERE.into(),
        network: "testkit".into(),
        ..SessionState::default()
    };
    (shared.session).update(cx, |session, cx| session.seed(here, cx));
    run_out(cx);
    (root, shared, cx)
}

fn reaches(root: &Entity<Root>, shared: &Shared, invite: &str, cx: &mut VisualTestContext) {
    assert_eq!(sheet_up(root, cx), (Some(Sheet::Switch), false));
    let out = shared
        .session
        .read_with(cx, |session, _| session.get().clone());
    assert!(out.connecting, "nothing is reached for");
    assert!(out.reaching.ends_with(".invalid"), "{}", out.reaching);
    assert_eq!(out.endpoint, invite);
    assert_eq!(out.connected_rpc, HERE, "the network in hand was left");
}

pub(super) fn scan(root: &Entity<Root>, cx: &mut VisualTestContext) -> Entity<Scanner> {
    let scanner = cx.new(|_| Scanner::default());
    let opened = scanner.clone();
    scan_through(root, move |_| opened.clone(), cx);
    assert!(cx.debug_bounds("scan/square").is_some(), "no scan is drawn");
    scanner
}

fn scan_through(
    root: &Entity<Root>,
    opens: impl Fn(&mut App) -> Entity<Scanner> + 'static,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| {
        root.update(cx, |root, cx| {
            super::super::scan::over(root, std::rc::Rc::new(opens), window, cx)
        })
    });
    run_out(cx);
}

fn scans(root: &Entity<Root>, cx: &mut VisualTestContext) -> bool {
    root.read_with(cx, |root, _| root.scan.is_some())
}

fn said(scanner: &Entity<Scanner>, text: &str, cx: &mut VisualTestContext) {
    scanner.update(cx, |_, cx| cx.emit(Scanned(text.to_owned())));
    run_out(cx);
}

#[gpui_kit::test]
fn an_opened_invite_reaches_its_network_with_no_press(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_a_network(cx);
    let invite = invite();
    root.update(cx, |root, cx| root.take_link(invite.clone(), cx));
    run_out(cx);
    reaches(&root, &shared, &invite, cx);
}

/// Pressed in another app, it starts the phone on that very network, whose node has yet to answer.
#[gpui_kit::test]
fn the_link_of_the_network_in_hand_asks_for_no_other(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_a_network(cx);
    let chain = "testkit-07070707".parse().expect("a chain id");
    let own = ducktape_host::backend::bare_link(&chain).expect("a link");
    let unheard = SessionState {
        connected: true,
        connecting: true,
        connected_rpc: own.node.clone(),
        reaching: own.node.clone(),
        network: "testkit".into(),
        chain: chain.to_string(),
        link: Link::Unheard,
        ..SessionState::default()
    };
    let away = SessionState {
        connecting: false,
        reaching: String::new(),
        link: Link::Away(Silence::Unexplained),
        ..unheard.clone()
    };
    for stands in [unheard, away] {
        (shared.session).update(cx, |session, cx| session.seed(stands.clone(), cx));
        run_out(cx);
        root.update(cx, |root, cx| root.take_link(own.link.clone(), cx));
        run_out(cx);
        assert_eq!(sheet_up(&root, cx).0, None, "{:?}", stands.link);
        let asked = (shared.session).read_with(cx, |session, _| session.get().clone());
        assert_eq!(asked.connected_rpc, own.node);
    }
}

#[gpui_kit::test]
fn an_invite_ios_hands_over_with_one_more_slash_reaches_its_network(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_a_network(cx);
    let handed = invite().replacen("duck://", "duck:///", 1);
    root.update(cx, |root, cx| root.take_link(handed.clone(), cx));
    run_out(cx);
    reaches(&root, &shared, &handed, cx);
}

#[gpui_kit::test]
fn an_invite_pressed_in_a_view_reaches_its_network_too(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_a_network(cx);
    let invite = invite();
    root.update(cx, |root, cx| root.open_link(1, &invite, cx));
    run_out(cx);
    reaches(&root, &shared, &invite, cx);
}

#[gpui_kit::test]
fn a_broken_invite_opened_is_said_under_the_field(cx: &mut TestAppContext) {
    let (root, _, cx) = on_a_network(cx);
    root.update(cx, |root, cx| root.take_link("duck://#AB".into(), cx));
    run_out(cx);
    assert_eq!(sheet_up(&root, cx), (Some(Sheet::Switch), false));
    let join = root.read_with(cx, |root, _| root.join.clone());
    let refused = join.read_with(cx, |join, _| join.refused.clone());
    let refused = english(refused.unwrap_or_default());
    assert!(
        refused.starts_with("This link was cut short"),
        "{refused:?}"
    );
}

#[gpui_kit::test]
fn the_scan_goes_on_at_an_invite_alone(cx: &mut TestAppContext) {
    let (root, shared, cx) = on_a_network(cx);
    show_switch(&root, cx);
    let scanner = scan(&root, cx);
    said(&scanner, "https://example.org/menu", cx);
    assert!(scans(&root, cx), "a code that is no invite ended the scan");
    let reaching = shared
        .session
        .read_with(cx, |session, _| session.get().connecting);
    assert!(!reaching, "a code that is no invite was tried as a node");
    let invite = invite();
    said(&scanner, &invite, cx);
    assert!(!scans(&root, cx), "the scan stays over the join");
    reaches(&root, &shared, &invite, cx);
}

#[gpui_kit::test]
fn back_leaves_the_scan_for_the_screen_it_was_opened_from(cx: &mut TestAppContext) {
    let (root, _, cx) = on_a_network(cx);
    show_switch(&root, cx);
    scan(&root, cx);
    root.update(cx, |root, cx| root.back(cx));
    run_out(cx);
    assert!(!scans(&root, cx));
    scan(&root, cx);
    click("scan/close", cx);
    assert!(!scans(&root, cx));
    assert_eq!(sheet_up(&root, cx), (Some(Sheet::Switch), false));
}

#[gpui_kit::test]
fn a_camera_that_stopped_says_why_and_is_tried_again_on_a_press(cx: &mut TestAppContext) {
    use ducktape_av::Status;
    let (root, _, cx) = on_a_network(cx);
    let hot = || Phrase::as_is("The phone cools down.");
    let ways = |cx: &mut VisualTestContext| {
        ["scan/square", "scan/again", "scan/settings"].map(|id| cx.debug_bounds(id).is_some())
    };
    let off = match ducktape_av::settings_page(ducktape_av::Kind::Camera) {
        Some(_) => [false, false, true],
        None => [false, true, false],
    };
    let stops_as = |status: Status| {
        let stops = std::cell::Cell::new(Some(status));
        move |cx: &mut App| match stops.take() {
            Some(status) => cx.new(|cx| Scanner::at_for_test(status, cx)),
            None => cx.new(|_| Scanner::default()),
        }
    };
    for (status, offers) in [
        (Status::Live, [true, false, false]),
        (Status::Denied, off),
        (Status::NoDevice, [false, true, false]),
        (Status::Failed(hot()), [false, true, false]),
        (Status::Paused(hot()), [false, true, false]),
    ] {
        scan_through(&root, stops_as(status.clone()), cx);
        assert_eq!(ways(cx), offers, "{status:?}");
        click("scan/close", cx);
        assert!(!scans(&root, cx));
    }
    scan_through(&root, stops_as(Status::Paused(hot())), cx);
    click("scan/again", cx);
    assert!(scans(&root, cx));
    assert_eq!(
        ways(cx),
        [true, false, false],
        "the camera that stopped is still the one looked through"
    );
}

#[gpui_kit::test]
fn a_link_opened_over_the_scan_takes_its_place(cx: &mut TestAppContext) {
    const PROGRAM: &str = "scan-link-target";
    let (root, shared, cx) = on_a_network(cx);
    let chain = ducklink::ChainId::of("testkit", &[0; 32]).unwrap();
    let link = ducklink::mint(&chain.to_string(), PROGRAM, &["room", "42"]).unwrap();
    shared.session.update(cx, |session, cx| {
        let here = SessionState {
            chain: chain.to_string(),
            ..session.get().clone()
        };
        session.seed(here, cx)
    });
    shared.rail.update(cx, |rail, cx| {
        rail.read_off(Roster::listing(&[PROGRAM]), cx)
    });
    run_out(cx);
    show_switch(&root, cx);
    scan(&root, cx);
    root.update(cx, |root, cx| root.take_link(link, cx));
    run_out(cx);
    assert_eq!(sheet_up(&root, cx).0, None, "the link was not opened");
    assert!(
        !scans(&root, cx),
        "the scan stays over what the link opened"
    );
}

#[gpui_kit::test]
fn the_scan_goes_with_the_join_it_was_opened_from(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    let shown = root.read_with(cx, |root, _| root.shared.screen.clone());
    shown.update(cx, |shown, cx| shown.set(Screen::Connect, cx));
    run_out(cx);
    scan(&root, cx);
    shown.update(cx, |shown, cx| shown.set(Screen::Desk, cx));
    run_out(cx);
    assert!(!scans(&root, cx), "the scan stays over the network joined");
}
