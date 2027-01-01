//! The network's page from the drawer, and how Add a device brings another here.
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

fn typing_the_code(root: &Entity<Root>, cx: &mut VisualTestContext) -> bool {
    let code = root.read_with(cx, |root, _| root.code.clone());
    cx.update(|window, cx| code.read(cx).focus_handle(cx).is_focused(window))
}

fn copied(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|held| held.text())
}

#[gpui_kit::test]
fn the_current_network_opens_the_page_its_program_put_in_settings(cx: &mut TestAppContext) {
    const VIEW: &str = "phone-drawer-page";
    ducktape_host::contract::testing::touch_first_for_test(true);
    let (root, shared, cx) = on(ON_THE_WEB, cx);
    let menus = r#"[{"menu":"network","route":"ours","icon":"icons/bot.svg","name":"About us"}]"#;
    let says = [
        ("name", "Our network"),
        ("group", "Monitor"),
        ("menus", menus),
    ];
    runtime::seat_saying_for_test(&shared.net.network, VIEW, &says);
    pages::lists(&shared, &[VIEW], cx);
    click("home/networks", cx);
    assert!(!drawn("networks/leads-in", cx));
    click("networks/https://garage.example.org", cx);
    let Page::Program(VIEW, seat) = root.read_with(cx, |root, cx| root.page(cx)) else {
        panic!("the network's page did not open");
    };
    assert_eq!(
        runtime::take_route(&shared.net.network, VIEW, seat).as_deref(),
        Some("ours")
    );
}

#[gpui_kit::test]
fn a_network_without_a_page_opens_networks_in_settings(cx: &mut TestAppContext) {
    let (root, _, cx) = on(AT_HOME, cx);
    click("home/networks", cx);
    click("networks/http://127.0.0.1:1", cx);
    assert_eq!(
        root.read_with(cx, |root, cx| root.page(cx)),
        Page::Root(Tab::Account)
    );
}

#[gpui_kit::test]
fn add_a_device_shows_what_brings_it_here_and_leaves_the_keyboard_down(cx: &mut TestAppContext) {
    let (root, _, cx) = on(ON_THE_WEB, cx);
    show_approve(&root, cx);
    assert!(drawn("approve/link", cx) && drawn("approve/code", cx));
    assert!(
        !typing_the_code(&root, cx),
        "the keyboard would cover the code"
    );
    click("approve/copy-link", cx);
    assert_eq!(copied(cx).as_deref(), Some(ON_THE_WEB));
    click("approve/share-link", cx);
    assert_eq!(SHARED.with(|shared| shared.take()), [ON_THE_WEB]);
    root.update(cx, |root, cx| root.close_sheet(cx));
    run_out(cx);

    let (root, _, cx) = on(AT_HOME, cx);
    show_approve(&root, cx);
    assert!(
        !drawn("approve/link", cx),
        "an address that opens on this phone alone was shown to another"
    );
    assert!(
        typing_the_code(&root, cx),
        "nothing but the field stands there"
    );
}

#[gpui_kit::test]
fn the_code_below_the_qr_stays_in_sight_as_the_sheet_shrinks(cx: &mut TestAppContext) {
    use ducktape_host::contract::testing::{
        insets_for_test, tells_the_keyboard_ahead_for_test, touch_first_for_test,
    };
    use gpui_kit::{Edges, WindowInsets, size};

    touch_first_for_test(true);
    tells_the_keyboard_ahead_for_test(true);
    let (root, _, cx) = on(ON_THE_WEB, cx);
    cx.simulate_resize(size(px(390.), px(844.)));
    show_approve(&root, cx);
    assert!(drawn("approve/link", cx));
    click("approve/code", cx);
    assert!(typing_the_code(&root, cx));
    let before = cx.debug_bounds("approve/code").expect("the code box");
    let page = root.read_with(cx, |root, _| root.sheet_scroll.clone());
    let covered = WindowInsets {
        ime: Edges {
            bottom: px(300.),
            ..Default::default()
        },
        ..Default::default()
    };
    insets_for_test(covered.clone());
    cx.simulate_insets_change(covered);
    root.update(cx, |_, cx| cx.notify());
    frames(cx);
    run_out(cx);
    let seen = page.bounds();
    assert_eq!(seen.bottom(), px(544.));
    assert!(
        before.bottom() > seen.bottom(),
        "the keyboard missed the box"
    );
    let after = cx.debug_bounds("approve/code").expect("the code box");
    assert!(
        seen.top() <= after.top() && after.bottom() <= seen.bottom(),
        "{after:?} in {seen:?}"
    );

    page.set_offset(Default::default());
    root.update(cx, |_, cx| cx.notify());
    run_out(cx);
    assert!(typing_the_code(&root, cx));
    assert_eq!(
        page.offset().y,
        px(0.),
        "scrolling back to the QR must stick"
    );
    insets_for_test(WindowInsets::default());
    cx.simulate_insets_change(WindowInsets::default());
    tells_the_keyboard_ahead_for_test(false);
    touch_first_for_test(false);
}
