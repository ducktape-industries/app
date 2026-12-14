use super::*;
use ducktape_host::backend::RecentEndpoint;
use ducktape_host::session::{KnownState, SessionState};

const NORTH: &str = "https://north.example";
const OTHER_NORTH: &str = "https://second-north.example";
const SOUTH: &str = "https://south.example";

fn seeded(root: &Entity<Root>, cx: &mut VisualTestContext) -> Shared {
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let node = |url: &str, genesis| RecentEndpoint {
        network: "lab".into(),
        url: url.into(),
        genesis: Some([genesis; 32]),
        ..Default::default()
    };
    let known = KnownState {
        recent_endpoints: vec![node(OTHER_NORTH, 1), node(NORTH, 1), node(SOUTH, 2)],
        ..Default::default()
    };
    let connected = SessionState {
        connected: true,
        connected_rpc: NORTH.into(),
        network: "lab".into(),
        ..SessionState::default()
    };
    shared.known.update(cx, |knowns, cx| knowns.seed(known, cx));
    shared
        .session
        .update(cx, |session, cx| session.seed(connected, cx));
    frames(cx);
    shared
}

fn tap(id: &'static str, cx: &mut VisualTestContext) {
    cx.update(ducktape_host::render::draw_frame);
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), gpui_kit::Modifiers::none());
    run_out(cx);
}

#[gpui_kit::test]
fn the_row_shows_and_sends_the_address_in_hand_even_during_a_switch(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    let shared = seeded(&root, cx);
    let session =
        |cx: &mut VisualTestContext| shared.session.read_with(cx, |it, _| it.get().clone());
    tap("home/networks", cx);
    tap("networks/https://north.example/label", cx);
    assert!(!session(cx).connecting);
    tap("home/networks", cx);
    tap("networks/https://south.example/mark", cx);
    assert_eq!(session(cx).reaching, SOUTH);
    assert_eq!(session(cx).connected_rpc, NORTH);
    assert!(root.read_with(cx, |root, _| root.drawer.is_none()));
    tap("home/networks", cx);
    tap("networks/close", cx);
    assert_eq!(session(cx).reaching, SOUTH);
    tap("home/networks", cx);
    tap("networks/https://north.example/mark", cx);
    assert_eq!(session(cx).reaching, NORTH);
    assert_eq!(session(cx).connected_rpc, NORTH);
}

fn press(key: &str, cx: &mut VisualTestContext) {
    use gpui_kit::{KeyDownEvent, KeyUpEvent, Keystroke};
    let keystroke =
        cx.update(|_, cx| Keystroke::parse_with_os(key, cx.platform_info().os).unwrap());
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    cx.update(ducktape_host::render::draw_frame);
}

#[gpui_kit::test]
fn the_title_opens_by_key_and_escape_restores_it_without_choosing(cx: &mut TestAppContext) {
    let (root, _, cx) = phone(cx);
    let shared = seeded(&root, cx);
    let title = root.read_with(cx, |root, _| root.network_keys.title.clone());
    assert!(cx.update(|window, _| title.is_focused(window)));
    press("enter", cx);
    run_out(cx);
    assert!(root.read_with(cx, |root, _| matches!(
        root.drawer,
        Some(networks::Drawer::Open)
    )));
    press("tab", cx);
    press("escape", cx);
    run_out(cx);
    assert!(cx.update(|window, _| title.is_focused(window)));
    assert!(root.read_with(cx, |root, _| root.drawer.is_none()));
    assert!(
        !shared
            .session
            .read_with(cx, |session, _| session.get().connecting)
    );
    press("enter", cx);
    run_out(cx);
    press("tab", cx);
    press("tab", cx);
    press("enter", cx);
    run_out(cx);
    assert_eq!(
        shared
            .session
            .read_with(cx, |it, _| it.get().reaching.clone()),
        SOUTH
    );
}
