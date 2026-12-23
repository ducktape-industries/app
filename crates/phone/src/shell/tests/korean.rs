//! The phone's pages, sheets and join steps with Korean chosen: none of them holds words left in
//! English. A name, an address and a unit are the same in either language (`AS_IS`).
use super::*;
use ducktape_host::backend::{RecentEndpoint, Retype};
use ducktape_host::locale::{choose, left_in_english};
use ducktape_host::session::{AccountStep, KnownState, Link, SessionState, networks_of};

const AS_IS: [&str; 12] = [
    "Ducktape",
    "lab",
    "http",
    "https",
    "duckpond",
    "ducktape",
    "industries",
    "English",
    "MiB",
    "KiB",
    "stable",
    "dev",
];

fn phone_in_korean(
    cx: &mut TestAppContext,
) -> (Entity<Root>, Entity<Stack>, &mut VisualTestContext) {
    cx.update(ducktape_host::ax::natives::serve);
    let (root, stack, cx) = phone(cx);
    cx.update(|_, cx| choose(Some("ko"), cx));
    cx.run_until_parked();
    (root, stack, cx)
}

fn left(place: &str, cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(ducktape_host::render::draw_frame);
    let left = cx.update(|_, cx| left_in_english(&AS_IS, cx));
    left.into_iter()
        .map(|said| format!("{place}: {said}"))
        .collect()
}

#[gpui_kit::test]
fn every_tab_and_sheet_speaks_korean(cx: &mut TestAppContext) {
    let (root, _, cx) = phone_in_korean(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let mut found = Vec::new();
    for tab in ["tab/home", "tab/notifications", "tab/account"] {
        click(tab, cx);
        found.extend(left(tab, cx));
    }
    seed_found(&shared, Some("A1F3 09C2"), false, cx);
    run_out(cx);
    for sheet in [
        Sheet::AddDevice,
        Sheet::Switch,
        Sheet::Program(PROGRAM),
        Sheet::Notifications(PROGRAM),
    ] {
        root.update(cx, |root, cx| {
            root.sheet = Some(sheet);
            cx.notify();
        });
        run_out(cx);
        found.extend(left(&format!("{sheet:?}"), cx));
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[gpui_kit::test]
fn a_networks_page_and_its_sheets_speak_korean(cx: &mut TestAppContext) {
    const OTHER_NODE: &str = "http://lab:2";
    const UNADDRESSED: &str = "https://ab.cd.invalid";
    let (root, _, cx) = phone_in_korean(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let node = |url: &str, network: &str, genesis| RecentEndpoint {
        url: url.into(),
        network: network.into(),
        founded: 1,
        genesis: Some([genesis; 32]),
        ..Default::default()
    };
    let known = KnownState::reached(vec![
        node("http://lab", "lab", 1),
        node(OTHER_NODE, "lab", 1),
        node(UNADDRESSED, "lab", 1),
        node("http://dev", "dev", 2),
    ]);
    let mut connected = SessionState {
        connected: true,
        connected_rpc: "http://lab".into(),
        network: "lab".into(),
        ..SessionState::default()
    };
    let keys = networks_of(&known, &connected);
    let [here, there] = [&keys[0], &keys[1]].map(network::key);
    shared.known.update(cx, |it, cx| it.seed(known, cx));
    click("tab/account", cx);
    let mut found = Vec::new();
    for link in [Link::Connected, Link::Reconnecting, Link::Offline] {
        connected.link = link;
        let state = connected.clone();
        (shared.session).update(cx, |session, cx| session.seed(state, cx));
        for named in [here, there] {
            root.update(cx, |root, cx| root.show_network(named, cx));
            run_out(cx);
            found.extend(left(named, cx));
            root.update(cx, |root, cx| root.back(cx));
            run_out(cx);
            found.extend(left("the list", cx));
        }
    }
    for sheet in [
        Sheet::Node(OTHER_NODE),
        Sheet::Node(UNADDRESSED),
        Sheet::ForgetNetwork(here),
        Sheet::ForgetNetwork(there),
    ] {
        root.update(cx, |root, cx| root.show(sheet, cx));
        run_out(cx);
        found.extend(left(&format!("{sheet:?}"), cx));
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[gpui_kit::test]
fn a_programs_title_row_speaks_korean(cx: &mut TestAppContext) {
    ducktape_host::contract::testing::touch_first_for_test(true);
    let (root, _, cx) = phone_in_korean(cx);
    one_page(
        &root,
        "lab",
        vec![strip(Some("top"), 100., Some(2000.))],
        cx,
    );
    for held in ["title-row/back", "title-row/more"] {
        assert!(cx.debug_bounds(held).is_some(), "{held} is not drawn");
    }
    let found = left("a program's title row", cx);
    ducktape_host::contract::testing::touch_first_for_test(false);
    assert!(found.is_empty(), "{found:#?}");
}

#[gpui_kit::test]
fn every_join_step_speaks_korean(cx: &mut TestAppContext) {
    let (root, _, cx) = phone_in_korean(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let mut found = Vec::new();
    for screen in [
        Screen::Connect,
        Screen::Unlock { awaiting: false },
        Screen::Unlock { awaiting: true },
        Screen::Phrase { quiz: None },
        Screen::Phrase {
            quiz: Some([0, 1, 2]),
        },
        Screen::Recover { retype: None },
        Screen::Recover {
            retype: Some(Retype::OpenMessages),
        },
        Screen::Recover {
            retype: Some(Retype::Move),
        },
        Screen::Account {
            step: AccountStep::Name,
        },
        Screen::Account {
            step: AccountStep::Link,
        },
    ] {
        shared.screen.update(cx, |shown, cx| shown.set(screen, cx));
        run_out(cx);
        found.extend(left(&format!("{screen:?}"), cx));
    }
    assert!(found.is_empty(), "{found:#?}");
}
