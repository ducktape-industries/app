//! Every screen of the phone's own, one after another as a test walks them: the tabs, the sheets, a
//! network's page, a program's title row and the steps of joining.
use super::*;
use ducktape_host::backend::{RecentEndpoint, Retype, Typed};
use ducktape_host::session::{AccountStep, KnownState, Link, SessionState, Silence, networks_of};

/// Told where the phone stands, once everything there is drawn and at rest.
pub(super) type Visit<'a> = &'a mut dyn FnMut(&str, &mut VisualTestContext);

pub(super) fn tabs_and_sheets(root: &Entity<Root>, cx: &mut VisualTestContext, visit: Visit<'_>) {
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    for tab in ["tab/home", "tab/notifications", "tab/account"] {
        click(tab, cx);
        visit(tab, cx);
    }
    seed_found(&shared, Some("A1F3 09C2"), false, cx);
    run_out(cx);
    for sheet in [
        Sheet::AddDevice,
        Sheet::Switch,
        Sheet::Notifications(PROGRAM),
        Sheet::Program(PROGRAM),
    ] {
        root.update(cx, |root, cx| {
            root.sheet = Some(sheet);
            cx.notify();
        });
        run_out(cx);
        visit(&format!("{sheet:?}"), cx);
    }
}

pub(super) fn a_networks_page_and_its_sheets(
    root: &Entity<Root>,
    cx: &mut VisualTestContext,
    visit: Visit<'_>,
) {
    const OTHER_NODE: &str = "http://lab:2";
    const UNADDRESSED: &str = "https://ab.cd.invalid";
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
    let silences = [Silence::Unexplained, Silence::Barred].map(Link::Away);
    for link in [Link::Connected].into_iter().chain(silences) {
        connected.link = link;
        let state = connected.clone();
        (shared.session).update(cx, |session, cx| session.seed(state, cx));
        for named in [here, there] {
            root.update(cx, |root, cx| root.show_network(named, cx));
            run_out(cx);
            visit(named, cx);
            root.update(cx, |root, cx| root.back(cx));
            run_out(cx);
            visit("the list", cx);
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
        visit(&format!("{sheet:?}"), cx);
    }
}

pub(super) fn a_programs_title_row(
    root: &Entity<Root>,
    cx: &mut VisualTestContext,
    visit: Visit<'_>,
) {
    let page = vec![strip(Some("top"), 100., Some(2000.))];
    one_page(root, "lab", page, cx);
    for held in ["title-row/back", "title-row/more"] {
        assert!(cx.debug_bounds(held).is_some(), "{held} is not drawn");
    }
    visit("a program's title row", cx);
}

pub(super) fn the_steps_of_joining(
    root: &Entity<Root>,
    cx: &mut VisualTestContext,
    visit: Visit<'_>,
) {
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    for screen in [
        Screen::Connect,
        Screen::Unlock { awaiting: false },
        Screen::Unlock { awaiting: true },
        Screen::Phrase,
        Screen::Recover {
            typed: Typed::ToJoin,
        },
        Screen::Recover {
            typed: Typed::Again(Retype::OpenMessages),
        },
        Screen::Recover {
            typed: Typed::Again(Retype::Move),
        },
        Screen::Recover {
            typed: Typed::ToApprove,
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
        visit(&format!("{screen:?}"), cx);
    }
    shared.account.update(cx, |account, cx| {
        let mut state = account.get().clone();
        state.reads_only = true;
        account.seed(state, None, None, cx);
    });
    let ended = Screen::Unlock { awaiting: false };
    shared.screen.update(cx, |shown, cx| shown.set(ended, cx));
    run_out(cx);
    for held in ["join/link-ended", "join/link-ended/again"] {
        assert!(cx.debug_bounds(held).is_some(), "{held} is not drawn");
    }
    assert!(cx.debug_bounds("join/node").is_none());
    visit("a link that opens nothing any more", cx);
}
