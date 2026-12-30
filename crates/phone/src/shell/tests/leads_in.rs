//! Where the network in hand is, as the drawer and its sheet say it, and "Add a device", whose sheet brings another
//! device there.
use super::*;
use crate::os::SHARED;
use ducktape_host::backend::{KeySeat, RecentEndpoint};
use ducktape_host::session::{KnownState, SessionState};

const ON_THE_WEB: &str = "https://garage.example.org";
const AT_HOME: &str = "http://127.0.0.1:1";

fn on<'a>(
    url: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<Root>, Shared, &'a mut VisualTestContext) {
    let (root, _, cx) = phone(cx);
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let mut known = KnownState::reached(vec![RecentEndpoint {
        url: url.into(),
        network: "garage".into(),
        ..RecentEndpoint::default()
    }]);
    known.networks[0].by_link.every_app_finds = Some(false);
    (shared.known).update(cx, |it, cx| it.seed(known, cx));
    let connected = SessionState {
        connected: true,
        connected_rpc: url.into(),
        network: "garage".into(),
        ..SessionState::default()
    };
    (shared.session).update(cx, |session, cx| session.seed(connected, cx));
    let on_an_account = AccountState {
        key: KeySeat::Open("07".repeat(32)),
        account: Some(Some((9, "ada".into()))),
        ..AccountState::default()
    };
    (shared.account).update(cx, |it, cx| it.seed(on_an_account, None, None, cx));
    run_out(cx);
    (root, shared, cx)
}

fn drawn(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(id).is_some()
}

fn opened_from_the_drawer(root: &Entity<Root>, cx: &mut VisualTestContext) {
    click("home/networks", cx);
    click("networks/leads-in", cx);
    assert_eq!(sheet_up(root, cx), (Some(Sheet::LeadsIn), false));
}

fn copied(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|held| held.text())
}

#[gpui_kit::test]
fn the_row_under_the_networks_name_shows_what_leads_there_to_scan_copy_and_send(
    cx: &mut TestAppContext,
) {
    let (root, _, cx) = on(ON_THE_WEB, cx);
    opened_from_the_drawer(&root, cx);
    assert!(drawn("leads-in/code", cx), "no code to scan");
    click("leads-in/copy", cx);
    assert_eq!(copied(cx).as_deref(), Some(ON_THE_WEB));
    click("leads-in/share", cx);
    assert_eq!(SHARED.with(|shared| shared.take()), [ON_THE_WEB]);
    click("leads-in/add-device", cx);
    assert_eq!(sheet_up(&root, cx), (Some(Sheet::AddDevice), false));
}

#[gpui_kit::test]
fn where_nothing_leads_there_the_sheet_says_what_works_instead(cx: &mut TestAppContext) {
    let (root, _, cx) = on(AT_HOME, cx);
    opened_from_the_drawer(&root, cx);
    for of_a_lead in ["leads-in/code", "leads-in/copy", "leads-in/share"] {
        assert!(
            !drawn(of_a_lead, cx),
            "{of_a_lead} of an address of this phone alone"
        );
    }
    assert!(drawn("leads-in/add-device", cx));
}

#[gpui_kit::test]
fn add_a_device_shows_what_brings_it_here_and_leaves_the_keyboard_down(cx: &mut TestAppContext) {
    let (root, _, cx) = on(ON_THE_WEB, cx);
    show_approve(&root, cx);
    assert!(drawn("approve/link", cx) && drawn("approve/code", cx));
    let focused = |root: &Entity<Root>, cx: &mut VisualTestContext| {
        let code = root.read_with(cx, |root, _| root.code.clone());
        cx.update(|window, cx| code.read(cx).focus_handle(cx).is_focused(window))
    };
    assert!(!focused(&root, cx), "the keyboard would cover the code");
    click("approve/copy-link", cx);
    assert_eq!(copied(cx).as_deref(), Some(ON_THE_WEB));
    root.update(cx, |root, cx| root.close_sheet(cx));
    run_out(cx);

    let (root, _, cx) = on(AT_HOME, cx);
    show_approve(&root, cx);
    assert!(
        !drawn("approve/link", cx),
        "an address that opens on this phone alone was shown to another"
    );
    assert!(focused(&root, cx), "nothing but the field stands there");
}
