//! Two networks at once, each on its own Net: the console switching to B leaves a pop-out on A
//! with A's network, a notice of A's opens in B's window or in A's own, the console seats each
//! network's sidebar on it, and each network keeps its own windows, open no more once none of them
//! shows it.
//! A network the console left in its window keeps its views open beneath the one shown.
//! A launch opens the key of every network it connects, on the one answer the network shown asked for: a
//! network's notices are for the account of its key, so one left shut raises none until it is visited.
use super::tests::{desk_of, entities, source, status};
use super::{Entities, Net, Screen, Windows};
use crate::runtime::{WindowKey, slot};
use crate::shell::WindowKind;
use gpui_kit::{Bounds, Entity, TestAppContext, VisualTestContext, point, px, size};
use std::collections::BTreeMap;

const A: &str = "http://127.0.0.1:1";
const B: &str = "http://127.0.0.1:2";

struct Two {
    app: Entities,
    console: WindowKey,
    popped: WindowKey,
    instance: u64,
    a: Net,
    b: Net,
}

fn node(network: &str, height: u64) -> crate::backend::NodeStatus {
    crate::backend::NodeStatus {
        network: network.into(),
        genesis: [*network.as_bytes().last().expect("a name"); 32],
        ..status(height)
    }
}

fn net_of(app: &Entities, key: WindowKey, cx: &TestAppContext) -> Net {
    app.windows.read_with(cx, |windows, _| {
        windows.own(key).expect("its window").net.clone()
    })
}

fn chain_of(net: &Net, cx: &TestAppContext) -> String {
    net.session
        .read_with(cx, |session, _| session.get().chain.clone())
}

fn holder(app: &Entities, instance: u64, cx: &TestAppContext) -> WindowKey {
    app.windows.read_with(cx, |windows, cx| {
        let held = windows.by_window().iter().find(|(_, own)| {
            let layout = own.desk.read(cx).get();
            layout.panes.iter().any(|pane| pane.instance == instance)
        });
        *held.expect("the pane is on a desk").0
    })
}

/// A console on A's desk with `program` on it.
fn on_a(program: &'static str, cx: &mut TestAppContext) -> (Entities, WindowKey, Net) {
    cx.executor().allow_parking();
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    let at = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
    let console = app.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, Some(at), None, cx)
    });
    cx.run_until_parked();
    let on_a = source(|_| Ok(node("nets-a", 1))).0;
    app.session.update(cx, |session, cx| {
        session.connect_through(A.into(), on_a, cx)
    });
    cx.run_until_parked();
    let a = net_of(&app, console, cx);
    assert_eq!(
        chain_of(&a, cx),
        crate::runtime::chain_of(&node("nets-a", 1)),
        "the console did not reach A"
    );
    a.screen
        .update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    desk_of(&app, console, cx).update(cx, |desk, cx| {
        desk.resize((1280., 764.), cx);
        desk.seed(program, cx);
    });
    (app, console, a)
}

fn to_b(app: &Entities, console: WindowKey, cx: &mut TestAppContext) -> Net {
    let on_b = source(|_| Ok(node("nets-b", 1))).0;
    app.windows
        .update(cx, |windows, cx| windows.switch_through(B.into(), on_b, cx));
    cx.run_until_parked();
    net_of(app, console, cx)
}

/// A console on A with `program` popped out of it, then switched to B.
fn two(program: &'static str, cx: &mut TestAppContext) -> Two {
    let (app, console, a) = on_a(program, cx);
    let popped = app
        .windows
        .update(cx, |windows, cx| {
            windows.pop_out(console, 0, None, None, cx)
        })
        .expect("popped out");
    cx.run_until_parked();
    let instance = desk_of(&app, popped, cx).read_with(cx, |desk, _| desk.get().panes[0].instance);
    let b = to_b(&app, console, cx);
    Two {
        app,
        console,
        popped,
        instance,
        a,
        b,
    }
}

fn bind_the_sidebar(net: &Net, program: &'static str, cx: &mut TestAppContext) {
    net.chain.update(cx, |chain, cx| {
        let mut next = chain.clone();
        let mut node = next.node.clone().unwrap_or_else(|| status(1));
        node.roles = abi::Roles::from_iter([(slot::ROLE, program)]);
        next.node = Some(node);
        chain.set(next, cx);
    });
}

fn assert_the_sidebar_is_seated_on(
    net: &Net,
    app: &Entities,
    console: WindowKey,
    cx: &TestAppContext,
) {
    let hosted = app.windows.read_with(cx, |windows, cx| {
        windows
            .own(console)
            .expect("the console")
            .sidebar
            .read(cx)
            .hosted()
    });
    let hosted = hosted.expect("the console's slot seats the network's sidebar");
    let placed = net
        .seats
        .read_with(cx, |seats, _| seats.seat(hosted.instance).is_some());
    assert!(placed, "the sidebar's seat was never placed on its network");
    let slotted = slot::seated_instances().contains(&(hosted.program, hosted.instance));
    assert!(slotted, "the sidebar was never seated in the slot");
}

#[gpui_kit::test]
fn spotlight_lists_each_networks_view_by_its_name_and_a_pick_runs_on_its_own_network(
    cx: &mut TestAppContext,
) {
    const VIEW: &str = "nets-spotlight-view";
    let two = two("nets-spotlight-seed", cx);
    for net in [&two.a, &two.b] {
        crate::runtime::seat_compiled_for_test(&net.network, VIEW, "Shared view", "");
        let roster = crate::runtime::Roster::listing(&[VIEW]);
        net.rail.update(cx, |rail, cx| rail.read_off(roster, cx));
    }
    cx.run_until_parked();
    let (root, handle) = two.app.windows.read_with(cx, |windows, cx| {
        let root = windows.root(two.console, cx);
        (root, windows.handles()[&two.console])
    });
    let mut native = VisualTestContext::from_window(handle, cx);
    let overlays = native.update(|_, cx| root.read(cx).overlays());
    overlays.update(&mut native, |overlays, cx| {
        overlays.open(super::Overlay::Spotlight, cx)
    });
    native.run_until_parked();
    let rows = native.update(|_, cx| {
        let layer = root.read(cx).overlay_layer.clone().expect("its dialogs");
        layer.read(cx).rows(cx)
    });
    let (on_a, on_b) = (chain_of(&two.a, cx), chain_of(&two.b, cx));
    let shared: Vec<_> = (rows.iter())
        .filter(|row| row.spot == super::Spot::Open(VIEW))
        .collect();
    let chains: Vec<Option<&str>> = shared.iter().map(|row| row.chain()).collect();
    assert_eq!(chains.len(), 2, "the view once per network: {rows:?}");
    assert!(chains.contains(&Some(on_a.as_str())), "A's view: {rows:?}");
    assert!(chains.contains(&Some(on_b.as_str())), "B's view: {rows:?}");
    let picked = (shared.iter())
        .find(|row| row.chain() == Some(on_a.as_str()))
        .map(|row| row.picked())
        .expect("A's row");
    crate::shell::layers::tests::run_picked(&root, picked, &mut native);
    native.run_until_parked();
    let (home, shown) = two.app.windows.read_with(cx, |windows, cx| {
        let shown = (windows.by_window().values())
            .filter(|own| own.net == two.a)
            .any(|own| {
                (own.desk.read(cx).get().panes.iter()).any(|pane| pane.program() == Some(VIEW))
            });
        (windows.home().clone(), shown)
    });
    let console = two
        .app
        .windows
        .read_with(cx, |windows, _| windows.console());
    assert_eq!(
        console,
        Some(two.console),
        "A's row opened a second console"
    );
    assert!(home == two.a, "A's console came forward for A's row");
    assert!(shown, "A's view opened on A");
}

#[gpui_kit::test]
fn the_networks_programs_are_asked_only_for_the_text_spotlight_shows(cx: &mut TestAppContext) {
    let two = two("nets-searching-seed", cx);
    let windows = two.app.windows.clone();
    let spotlight = windows.read_with(cx, |windows, _| windows.spotlight().clone());
    let looked_for =
        |cx: &TestAppContext| windows.read_with(cx, |windows, cx| windows.looks_for(cx).to_owned());
    let typed = |text: &str, cx: &mut TestAppContext| {
        spotlight.update(cx, |spotlight, cx| spotlight.set_query(text.into(), cx));
        looked_for(cx)
    };
    let shown = |cx: &mut TestAppContext| {
        windows.update(cx, |windows, cx| windows.show_spotlight(None, cx));
        cx.run_until_parked();
    };
    assert_eq!(typed("plan", cx), "", "shut, it looks for nothing");
    shown(cx);
    assert_eq!(typed(" plans ", cx), "plans");
    assert_eq!(typed(" ", cx), "", "cleared");
    assert_eq!(typed("plans", cx), "plans", "looked for anew");
    windows.update(cx, |windows, cx| windows.asks(None, cx));
    assert_eq!(looked_for(cx), "", "Ask looks for nothing");
    shown(cx);
    assert_eq!(typed("plans", cx), "plans");
    windows.update(cx, |windows, cx| windows.toggle_spotlight(two.console, cx));
    assert_eq!(looked_for(cx), "", "closed");
}

#[gpui_kit::test]
fn a_typed_app_comes_first_on_the_network_of_the_window_spotlight_opens_over(
    cx: &mut TestAppContext,
) {
    use crate::backend::Layout;
    const VIEW: &str = "nets-in-front-view";
    let two = two("nets-in-front-seed", cx);
    for net in [&two.a, &two.b] {
        crate::runtime::seat_compiled_for_test(&net.network, VIEW, "Shared view", "");
        let roster = crate::runtime::Roster::listing(&[VIEW]);
        net.rail.update(cx, |rail, cx| rail.read_off(roster, cx));
    }
    let on_a = chain_of(&two.a, cx);
    let for_an_agent = |front: WindowKey, cx: &mut TestAppContext| {
        (two.app.windows).update(cx, |windows, cx| windows.raise(front, cx));
        cx.run_until_parked();
        let rows =
            cx.update(|cx| super::actions::rows(&two.app, "shared", &Default::default(), cx));
        let chains = rows.iter().map(|row| row.chain().map(str::to_owned));
        chains.collect::<Vec<_>>()
    };
    let over_a = for_an_agent(two.popped, cx);
    assert_eq!(over_a.len(), 2);
    assert_eq!(
        over_a,
        for_an_agent(two.console, cx),
        "an agent's list stands in one order whatever window is in front"
    );

    (two.b.screen).update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    (two.app.prefs).update(cx, |prefs, cx| prefs.set_layout(Layout::Headless, cx));
    cx.run_until_parked();
    (two.app.windows).update(cx, |windows, cx| windows.raise(two.popped, cx));
    cx.run_until_parked();
    (two.app.windows).update(cx, |windows, cx| windows.show_spotlight(None, cx));
    cx.run_until_parked();
    let spotlight = WindowKind::Dialog(super::Overlay::Spotlight);
    let (root, handle) = two.app.windows.read_with(cx, |windows, cx| {
        let open = (windows.by_window().iter()).find(|(_, own)| own.kind == spotlight);
        let key = *open.expect("a Spotlight window").0;
        (windows.root(key, cx), windows.handles()[&key])
    });
    let mut native = VisualTestContext::from_window(handle, cx);
    native.update(|window, cx| {
        ducktape_host::render::draw_frame(window, cx);
    });
    native.simulate_input("shared");
    native.run_until_parked();
    let first = native.update(|_, cx| {
        let layer = root.read(cx).overlay_layer.clone().expect("its dialogs");
        layer.read(cx).rows(cx)[0].chain().map(str::to_owned)
    });
    assert_eq!(
        first,
        Some(on_a),
        "Spotlight's own window is on B, the one it opened over on A"
    );
    on_one_desk(&two, cx);
}

#[gpui_kit::test]
fn a_spotlight_switch_to_a_held_network_moves_the_console_in_place(cx: &mut TestAppContext) {
    let two = two("nets-switch-held", cx);
    let (root, handle) = two.app.windows.read_with(cx, |windows, cx| {
        let root = windows.root(two.console, cx);
        (root, windows.handles()[&two.console])
    });
    let mut native = VisualTestContext::from_window(handle, cx);
    let switch = ducktape_host::session::NetworkAction::Switch(A.into());
    let picked = super::Picked {
        chain: None,
        spot: super::Spot::Network(switch),
    };
    crate::shell::layers::tests::run_picked(&root, picked, &mut native);
    native.run_until_parked();
    let (console, home) =
        (two.app.windows).read_with(cx, |windows, _| (windows.console(), windows.home().clone()));
    assert_eq!(
        console,
        Some(two.console),
        "the switch opened a second console"
    );
    assert!(home == two.a, "the console did not switch to A");
}

#[gpui_kit::test]
fn a_popout_keeps_its_network_while_the_console_switches(cx: &mut TestAppContext) {
    let two = two("nets-popout-view", cx);
    let (chain_a, chain_b) = (chain_of(&two.a, cx), chain_of(&two.b, cx));
    assert_ne!(chain_a, chain_b, "the console did not reach B");
    assert!(
        net_of(&two.app, two.popped, cx) == two.a,
        "the pop-out left A"
    );
    assert_eq!(holder(&two.app, two.instance, cx), two.popped);
    assert!(
        !std::sync::Arc::ptr_eq(&two.a.network, &two.b.network),
        "two chains on one network"
    );
    assert_eq!(two.a.network.chain(), Some(chain_a.as_str()));
    assert_eq!(two.b.network.chain(), Some(chain_b.as_str()));
}

#[gpui_kit::test]
fn the_console_seats_each_networks_sidebar_on_it_as_it_switches_there_and_back(
    cx: &mut TestAppContext,
) {
    const SIDEBAR: &str = "nets-sidebar-view";
    let two = two("nets-sidebar-seed", cx);
    two.app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
    cx.run_until_parked();
    bind_the_sidebar(&two.b, SIDEBAR, cx);
    cx.run_until_parked();
    assert_the_sidebar_is_seated_on(&two.b, &two.app, two.console, cx);
    bind_the_sidebar(&two.a, SIDEBAR, cx);
    cx.run_until_parked();
    let on_a = source(|_| Ok(node("nets-a", 1))).0;
    two.app
        .windows
        .update(cx, |windows, cx| windows.switch_through(A.into(), on_a, cx));
    cx.run_until_parked();
    assert!(
        net_of(&two.app, two.console, cx) == two.a,
        "the console did not come back to A"
    );
    assert_the_sidebar_is_seated_on(&two.a, &two.app, two.console, cx);
}

#[gpui_kit::test]
fn a_console_seats_the_sidebar_its_kept_list_names_until_a_node_answers(cx: &mut TestAppContext) {
    const KEPT: &str = "nets-kept-sidebar";
    const SAID: &str = "nets-said-sidebar";
    let (app, console, a) = on_a("nets-kept-seed", cx);
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
    let no_node = |cx: &mut TestAppContext| {
        a.chain
            .update(cx, |chain, cx| _ = chain.set(Default::default(), cx));
        cx.run_until_parked();
    };
    let seated = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, cx| {
            let own = windows.own(console).expect("the console");
            own.sidebar.read(cx).hosted().map(|hosted| hosted.program)
        })
    };
    no_node(cx);
    let kept = abi::Roles::from_iter([(slot::ROLE, KEPT)]);
    a.network.roster().bind(Some(kept));
    list(&a, &[KEPT, "nets-kept-chat"], cx);
    cx.run_until_parked();
    assert_eq!(seated(cx), Some(KEPT));
    assert_the_sidebar_is_seated_on(&a, &app, console, cx);
    bind_the_sidebar(&a, SAID, cx);
    cx.run_until_parked();
    assert_eq!(seated(cx), Some(SAID), "a node answered");
    no_node(cx);
    a.rail
        .update(cx, |rail, cx| rail.read_off(Default::default(), cx));
    cx.run_until_parked();
    assert_eq!(seated(cx), None, "nothing is listed");
}

/// B in front on its desk beside A, `popped` in a pop-out of A's, and both list [`LINKED`].
fn noticed(popped: &'static str, cx: &mut TestAppContext) -> Two {
    let two = two(popped, cx);
    sign_in_done(&two.b, cx);
    let mut programs = vec![popped, LINKED];
    programs.dedup();
    list(&two.a, &programs, cx);
    list(&two.b, &programs, cx);
    two
}

/// A notice of [`LINKED`] on `chain`, its banner acted on as the OS says it: the banner itself, or
/// one of its buttons.
fn banner(app: &Entities, chain: &str, action: &str, cx: &mut TestAppContext) {
    let link = format!("duck://{LINKED}/room/7");
    banner_of(app, chain, (LINKED, link), action, cx);
}

fn banner_of(
    app: &Entities,
    chain: &str,
    (program, link): (&str, String),
    action: &str,
    cx: &mut TestAppContext,
) {
    use crate::runtime::notify;
    let settings = app
        .prefs
        .read_with(cx, |prefs, _| prefs.get().notify.clone());
    let post = view_wire::methods::Notification {
        title: "ada".into(),
        body: "mentioned you".into(),
        link,
        ..Default::default()
    };
    let row = {
        let mut center = notify::center().lock();
        let _ = center.post(chain, &settings, program, "Linked", post, 0);
        let mut logged = center.entries(chain).filter(|entry| !entry.host());
        logged.next().expect("the notice is logged").id
    };
    let click = notify::Click::Row {
        chain: chain.to_owned(),
        row,
        opens_in: None,
    };
    let opened = (crate::os::pressed(click, action).and_then(notify::opened))
        .expect("the banner opens its row");
    let posted = super::windows::Posted::Banner(opened, None);
    (app.windows).update(cx, |windows, cx| windows.posted(posted, cx));
    cx.run_until_parked();
}

fn in_front(app: &Entities, cx: &TestAppContext) -> (Option<WindowKey>, Net) {
    (app.windows).read_with(cx, |windows, _| (windows.console(), windows.home().clone()))
}

fn shows_linked_in(app: &Entities, key: WindowKey, on: &Net, cx: &TestAppContext) -> bool {
    let shown = showing(app, LINKED, cx);
    matches!(&shown[..], [(at, net, _)] if (*at == key) & (net == on))
}

fn close(app: &Entities, key: WindowKey, cx: &mut TestAppContext) {
    let handle = (app.windows).read_with(cx, |windows, _| windows.handles()[&key]);
    cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window()))
        .expect("an open window");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn another_networks_notice_opens_in_the_window_in_front(cx: &mut TestAppContext) {
    let two = noticed("nets-notice-here", cx);
    let before = keys(&two.app, cx);
    banner(&two.app, &chain_of(&two.a, cx), "default", cx);
    assert!(
        in_front(&two.app, cx) == (Some(two.console), two.a.clone()),
        "the window in front did not switch to A"
    );
    assert_eq!(keys(&two.app, cx), before, "a window opened or closed");
    assert!(shows_linked_in(&two.app, two.console, &two.a, cx));
}

#[gpui_kit::test]
fn a_notice_with_no_link_opens_the_program_it_is_of_on_its_network(cx: &mut TestAppContext) {
    const POPPED: &str = "nets-notice-linkless";
    const NOTES: &str = "acme/nets-notes";
    let two = two(POPPED, cx);
    sign_in_done(&two.b, cx);
    list(&two.a, &[POPPED, NOTES], cx);
    list(&two.b, &[POPPED, NOTES], cx);
    let on_a = chain_of(&two.a, cx);
    banner_of(&two.app, &on_a, (NOTES, String::new()), "default", cx);
    let shown = showing(&two.app, NOTES, cx);
    assert!(
        matches!(&shown[..], [(at, net, _)] if (*at == two.console) & (*net == two.a)),
        "the notice's program did not open on A"
    );
}

#[gpui_kit::test]
fn another_networks_notice_opens_apart_by_its_button_and_the_window_in_front_stays(
    cx: &mut TestAppContext,
) {
    let two = noticed("nets-notice-apart", cx);
    banner(&two.app, &chain_of(&two.a, cx), "new_window", cx);
    let (front, on) = in_front(&two.app, cx);
    let front = front.expect("a console in front");
    assert_ne!(front, two.console, "B's window was taken for A");
    assert!(on == two.a, "the new window shows another network");
    assert!(shows_linked_in(&two.app, front, &two.a, cx));
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's window left B"
    );
}

#[gpui_kit::test]
fn a_window_keeps_its_door_name_as_another_networks_console_opens_in_front(
    cx: &mut TestAppContext,
) {
    let two = noticed("nets-door-names", cx);
    let named = |cx: &TestAppContext| {
        (two.app.windows).read_with(cx, |windows, _| {
            let served = windows.served().into_iter();
            served
                .map(|(name, key, _)| (key, name))
                .collect::<BTreeMap<_, _>>()
        })
    };
    let before = named(cx);
    assert_eq!(before[&two.console], "console");
    let on_a = in_a_console_of_its_own(&two, A, cx);
    assert_eq!(in_front(&two.app, cx).0, Some(on_a));
    let after = named(cx);
    for (key, name) in before {
        assert_eq!(after[&key], name);
    }
    assert_ne!(after[&on_a], "console");
}

#[gpui_kit::test]
fn a_notice_of_a_network_with_its_own_window_brings_that_one_forward_either_way(
    cx: &mut TestAppContext,
) {
    let two = noticed("nets-notice-own", cx);
    let on_a = in_a_console_of_its_own(&two, A, cx);
    for action in ["default", "new_window", "this_window"] {
        in_a_console_of_its_own(&two, B, cx);
        let before = keys(&two.app, cx);
        banner(&two.app, &chain_of(&two.a, cx), action, cx);
        assert!(
            in_front(&two.app, cx) == (Some(on_a), two.a.clone()),
            "{action}: A's window did not come forward"
        );
        assert_eq!(keys(&two.app, cx), before, "{action}: a window opened");
        assert!(
            net_of(&two.app, two.console, cx) == two.b,
            "{action}: B's window left B"
        );
        assert!(shows_linked_in(&two.app, on_a, &two.a, cx), "{action}");
    }
}

#[gpui_kit::test]
fn the_setting_places_a_plain_press_and_a_button_the_place_it_names(cx: &mut TestAppContext) {
    use crate::runtime::notify::OpensIn;
    let two = noticed("nets-notice-setting", cx);
    let chain = chain_of(&two.a, cx);
    (two.app.prefs).update(cx, |prefs, cx| {
        prefs.set_notify_other_network(OpensIn::NewWindow, cx)
    });
    banner(&two.app, &chain, "this_window", cx);
    assert!(
        in_front(&two.app, cx) == (Some(two.console), two.a.clone()),
        "the button did not open in this window"
    );
    act(
        &two,
        ducktape_host::session::NetworkAction::Switch(B.into()),
        &two.a,
        cx,
    );
    assert!(in_front(&two.app, cx) == (Some(two.console), two.b.clone()));
    banner(&two.app, &chain, "default", cx);
    let (front, on) = in_front(&two.app, cx);
    assert!(
        (front != Some(two.console)) & (on == two.a),
        "the setting was not followed"
    );
    assert!(net_of(&two.app, two.console, cx) == two.b);
}

#[gpui_kit::test]
fn another_networks_only_key_opens_where_its_other_notices_do(cx: &mut TestAppContext) {
    use crate::runtime::notify::OpensIn;
    use ducktape_host::session::AccountEvent;
    let two = noticed("nets-notice-only-key", cx);
    let pressed = |net: &Net, opens_in, cx: &mut TestAppContext| {
        (net.account).update(cx, |_, cx| cx.emit(AccountEvent::OnlyKeyMayGo(true)));
        cx.run_until_parked();
        let tag = format!("only-key/{}", chain_of(net, cx));
        let rows = (net.notifications).read_with(cx, |notifications, _| {
            notifications.rows_where(|entry| entry.tag == tag)
        });
        let [row] = &rows[..] else {
            panic!("the only key is told in {} rows", rows.len());
        };
        (two.app.windows).update(cx, |windows, cx| {
            windows.open_notice(&windows.home().clone(), row, opens_in, None, cx)
        });
        cx.run_until_parked();
    };
    pressed(&two.a, None, cx);
    assert!(
        in_front(&two.app, cx) == (Some(two.console), two.a.clone()),
        "the window in front did not switch to A"
    );
    pressed(&two.b, Some(OpensIn::NewWindow), cx);
    let (front, on) = in_front(&two.app, cx);
    assert!((on == two.b) & (front != Some(two.console)));
    assert!(
        net_of(&two.app, two.console, cx) == two.a,
        "A's window left A"
    );
}

#[gpui_kit::test]
fn a_notice_opens_a_console_when_none_is_open(cx: &mut TestAppContext) {
    let two = noticed("nets-notice-closed", cx);
    close(&two.app, two.console, cx);
    assert_eq!(in_front(&two.app, cx).0, None, "a console is still open");
    banner(&two.app, &chain_of(&two.b, cx), "default", cx);
    let (own, on) = in_front(&two.app, cx);
    let own = own.expect("B's console");
    assert!(on == two.b);
    assert!(shows_linked_in(&two.app, own, &two.b, cx));
    close(&two.app, own, cx);
    banner(&two.app, &chain_of(&two.a, cx), "default", cx);
    let (front, on) = in_front(&two.app, cx);
    assert!(on == two.a);
    assert!(shows_linked_in(
        &two.app,
        front.expect("A's console"),
        &two.a,
        cx
    ));
}

#[gpui_kit::test]
fn a_notices_own_pop_out_takes_it_and_the_console_stays(cx: &mut TestAppContext) {
    let two = noticed(LINKED, cx);
    let before = keys(&two.app, cx);
    for action in ["default", "new_window"] {
        banner(&two.app, &chain_of(&two.a, cx), action, cx);
        assert!(
            in_front(&two.app, cx) == (Some(two.console), two.b.clone()),
            "{action}: the console left B"
        );
        assert_eq!(keys(&two.app, cx), before, "{action}: a window opened");
        assert_eq!(
            crate::runtime::take_route(&two.a.network, LINKED, two.instance).as_deref(),
            Some("room/7"),
            "{action}: the pop-out was not handed the route"
        );
    }
}

#[gpui_kit::test]
fn the_last_of_two_notices_pressed_stays_in_front_when_the_first_network_connects(
    cx: &mut TestAppContext,
) {
    use crate::backend::{NetworkRecord, NodeRecord};
    const C: &str = "http://127.0.0.1:3";
    let two = noticed("nets-notice-twice", cx);
    let before = keys(&two.app, cx);
    let answers = node("nets-c", 1);
    let chain_c = crate::runtime::chain_of(&answers);
    (two.app.known).update(cx, |known, cx| {
        let mut state = known.get().clone();
        state.networks.push(NetworkRecord {
            network: answers.network,
            genesis: Some(answers.genesis),
            nodes: vec![NodeRecord {
                url: C.into(),
                ..NodeRecord::default()
            }],
            ..NetworkRecord::default()
        });
        known.seed(state, cx)
    });
    cx.run_until_parked();
    let c = (two.app.nets).update(cx, |nets, cx| nets.kept(chain_c.clone(), C.into(), cx));
    banner(&two.app, &chain_c, "default", cx);
    assert!(
        in_front(&two.app, cx) == (Some(two.console), c.clone()),
        "a network not reached yet does not show in this window"
    );
    banner(&two.app, &chain_of(&two.a, cx), "default", cx);
    let on_c = source(|_| Ok(node("nets-c", 1))).0;
    (c.session).update(cx, |session, cx| {
        session.connect_through(C.into(), on_c, cx)
    });
    cx.run_until_parked();
    assert_eq!(chain_of(&c, cx), chain_c, "C did not connect");
    list(&c, &[LINKED], cx);
    sign_in_done(&c, cx);
    assert!(
        in_front(&two.app, cx) == (Some(two.console), two.a.clone()),
        "the notice pressed first took the front back"
    );
    assert_eq!(keys(&two.app, cx), before, "a window opened by itself");
    assert!(shows_linked_in(&two.app, two.console, &two.a, cx));
}

#[gpui_kit::test]
fn in_separate_windows_a_notice_opens_its_program_alone(cx: &mut TestAppContext) {
    let two = noticed("nets-notice-separate", cx);
    separate_windows(&two, cx);
    let before = keys(&two.app, cx);
    banner(&two.app, &chain_of(&two.a, cx), "default", cx);
    let shown = showing(&two.app, LINKED, cx);
    let [(key, on, _)] = &shown[..] else {
        panic!("it opened in {} windows", shown.len());
    };
    assert!((*on == two.a) & !before.contains(key));
    assert_eq!(
        in_front(&two.app, cx).0,
        Some(two.console),
        "the control center is not the one that stood"
    );
}

#[gpui_kit::test]
fn the_notification_centre_is_told_the_network_the_console_shows(cx: &mut TestAppContext) {
    let two = noticed("nets-notice-told", cx);
    let (a, b) = (chain_of(&two.a, cx), chain_of(&two.b, cx));
    let told = || two.app.common.center.lock().console.clone();
    assert_eq!(told(), Some(b));
    banner(&two.app, &a, "default", cx);
    assert_eq!(told(), Some(a), "the console switched and it was not told");
    separate_windows(&two, cx);
    assert_eq!(told(), None, "separate windows open nothing in a console");
}

fn rail_of(two: &Two, cx: &TestAppContext) -> Vec<(String, bool, usize)> {
    two.app.windows.read_with(cx, |windows, cx| {
        let networks = &windows.own(two.console).expect("the console").networks;
        (networks.read(cx).get().tiles.iter())
            .map(|tile| {
                let network = &tile.network;
                (network.name.clone(), network.current(), tile.unread)
            })
            .collect()
    })
}

fn names_on_rail(two: &Two, cx: &TestAppContext) -> Vec<String> {
    (rail_of(two, cx).into_iter())
        .map(|(name, _, _)| name)
        .collect()
}

fn on_one_desk(two: &Two, cx: &mut TestAppContext) {
    two.app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
    cx.run_until_parked();
}

fn act(
    two: &Two,
    action: ducktape_host::session::NetworkAction,
    from: &Net,
    cx: &mut TestAppContext,
) {
    (two.app.windows).update(cx, |windows, cx| windows.act(action, &from.session, cx));
    cx.run_until_parked();
}

fn added(two: &Two, cx: &mut TestAppContext) -> WindowKey {
    act(two, ducktape_host::session::NetworkAction::Add, &two.b, cx);
    (two.app.windows)
        .read_with(cx, |windows, _| windows.console())
        .expect("a console in front")
}

#[gpui_kit::test]
fn a_browser_adds_a_network_in_a_tab_that_asks_for_one(cx: &mut TestAppContext) {
    use ducktape_host::contract::testing::{TestHost, host_for_test, windows_asked_for_test};
    let two = two("nets-added-in-a-tab", cx);
    host_for_test(TestHost::Web);
    windows_asked_for_test();
    act(&two, ducktape_host::session::NetworkAction::Add, &two.b, cx);
    let asked = [(TestHost::Web, "ducktape:connect".to_owned())];
    assert_eq!(windows_asked_for_test(), asked);
}

fn keys(app: &Entities, cx: &TestAppContext) -> Vec<WindowKey> {
    (app.windows).read_with(cx, |windows, _| {
        windows.by_window().keys().copied().collect()
    })
}

#[gpui_kit::test]
fn the_rail_tiles_each_network_with_its_own_unread_and_a_dropped_tile_takes_its_place(
    cx: &mut TestAppContext,
) {
    use ducktape_host::session::NetworkAction::Move;
    let two = two("nets-rail-seed", cx);
    on_one_desk(&two, cx);
    let settings = ducktape_host::runtime::notify::Settings {
        banners: false,
        in_front: false,
        views: Default::default(),
        other_network: Default::default(),
        unasked: None,
    };
    let post = view_wire::methods::Notification {
        title: "a".into(),
        body: "b".into(),
        ..Default::default()
    };
    let chain = chain_of(&two.a, cx);
    let _ = (two.app.common.center.lock()).post(&chain, &settings, "chat", "Chat", post, 0);
    two.a
        .notifications
        .update(cx, |notifications, cx| _ = notifications.refresh(cx));
    cx.run_until_parked();
    assert_eq!(
        rail_of(&two, cx),
        [
            ("nets-a".to_owned(), false, 1),
            ("nets-b".to_owned(), true, 0)
        ]
    );
    act(&two, Move(B.into(), 0), &two.b, cx);
    assert_eq!(
        names_on_rail(&two, cx),
        ["nets-b", "nets-a"],
        "× the dropped tile did not take the first place"
    );
    act(&two, Move(B.into(), 1), &two.b, cx);
    assert_eq!(
        names_on_rail(&two, cx),
        ["nets-b", "nets-a"],
        "× a tile dropped on the one below it moved"
    );
    act(&two, Move(B.into(), 2), &two.b, cx);
    assert_eq!(
        names_on_rail(&two, cx),
        ["nets-a", "nets-b"],
        "× a tile dropped past the last did not go last"
    );
}

#[gpui_kit::test]
fn a_network_key_switches_to_the_network_at_its_place_never_to_the_windows_own(
    cx: &mut TestAppContext,
) {
    use ducktape_host::session::NetworkAction::Switch;
    let two = two("nets-network-keys", cx);
    on_one_desk(&two, cx);
    let names = names_on_rail(&two, cx);
    let place_of = |name: &str| names.iter().position(|it| it == name).expect("on the rail");
    let switch_at = |key: WindowKey, place: usize, cx: &TestAppContext| {
        let net = net_of(&two.app, key, cx);
        two.app
            .windows
            .read_with(cx, |windows, cx| windows.network_switch_at(&net, place, cx))
    };
    let console_to_a = switch_at(two.console, place_of("nets-a"), cx);
    assert_eq!(
        console_to_a,
        Some(Switch(A.into())),
        "× the console did not go to A"
    );
    assert_eq!(
        switch_at(two.console, place_of("nets-b"), cx),
        None,
        "× the console switched to its own network"
    );
    assert_eq!(
        switch_at(two.console, names.len(), cx),
        None,
        "× a place no network stands at switched"
    );
    assert_eq!(
        switch_at(two.popped, place_of("nets-b"), cx),
        Some(Switch(B.into())),
        "× the pop-out on A did not go to B"
    );
    assert_eq!(
        switch_at(two.popped, place_of("nets-a"), cx),
        None,
        "× the pop-out switched to its own network"
    );
}

fn resize(app: &Entities, key: WindowKey, w: f32, h: f32, cx: &mut TestAppContext) -> (f32, f32) {
    let handle = app
        .windows
        .read_with(cx, |windows, _| windows.handles()[&key]);
    let bounds = cx
        .update(|cx| {
            handle.update(cx, |_, window, cx| {
                window.resize(size(px(w), px(h)));
                window.bounds_changed(cx);
                window.bounds()
            })
        })
        .unwrap();
    cx.run_until_parked();
    (f32::from(bounds.size.width), f32::from(bounds.size.height))
}

fn kept_size(
    app: &Entities,
    chain: &str,
    console: bool,
    cx: &TestAppContext,
) -> Option<(f32, f32)> {
    let kept = app
        .windows
        .read_with(cx, |windows, _| windows.kept(chain))?;
    let window = kept
        .windows
        .iter()
        .find(|window| window.console == console)?;
    Some((window.frame.w, window.frame.h))
}

#[gpui_kit::test]
fn a_popout_left_on_a_network_the_console_switched_away_from_keeps_its_place(
    cx: &mut TestAppContext,
) {
    let two = two("nets-keep-popout", cx);
    let chain_a = chain_of(&two.a, cx);
    let console = kept_size(&two.app, &chain_a, true, cx);
    assert!(console.is_some(), "A's console was never kept");
    let moved = resize(&two.app, two.popped, 613., 419., cx);
    assert_eq!(
        kept_size(&two.app, &chain_a, false, cx),
        Some(moved),
        "the pop-out on A, with B's console in front, was not kept under A"
    );
    assert_eq!(
        kept_size(&two.app, &chain_a, true, cx),
        console,
        "A's kept console went as its pop-out was kept"
    );
}

#[gpui_kit::test]
fn a_parked_networks_console_keeps_its_place_as_it_moves(cx: &mut TestAppContext) {
    let two = two("nets-keep-parked", cx);
    two.b
        .screen
        .update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    cx.run_until_parked();
    let front = in_a_console_of_its_own(&two, A, cx);
    assert_ne!(front, two.console, "A's console is not in front");
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's console left B"
    );
    let moved = resize(&two.app, two.console, 1111., 777., cx);
    assert_eq!(
        kept_size(&two.app, &chain_of(&two.b, cx), true, cx),
        Some(moved),
        "B's console, parked behind A's, was not kept under B"
    );
}

#[gpui_kit::test]
fn a_network_forgotten_from_another_net_leaves_the_consoles_rail(cx: &mut TestAppContext) {
    use ducktape_host::session::NetworkAction::Forget;
    let two = two("nets-forget-seed", cx);
    on_one_desk(&two, cx);
    assert_eq!(names_on_rail(&two, cx), ["nets-a", "nets-b"]);
    act(&two, Forget(A.into()), &two.a, cx);
    assert_eq!(
        names_on_rail(&two, cx),
        ["nets-b"],
        "× the console's rail kept a network A's Net forgot"
    );
}

#[gpui_kit::test]
fn a_network_forgotten_whole_is_left_by_the_windows_that_show_it(cx: &mut TestAppContext) {
    use ducktape_host::session::NetworkAction::Leave;
    let two = two("nets-leave-behind", cx);
    on_one_desk(&two, cx);
    act(&two, Leave(A.into()), &two.b, cx);
    assert_eq!(names_on_rail(&two, cx), ["nets-b"]);
    assert_eq!(chain_of(&two.a, cx), "", "A is still followed");
    assert!(net_of(&two.app, two.console, cx) == two.b, "B was left too");
}

#[gpui_kit::test]
fn the_network_in_front_forgotten_leaves_its_console_at_connect(cx: &mut TestAppContext) {
    use ducktape_host::session::NetworkAction::Leave;
    let two = two("nets-leave-front", cx);
    on_one_desk(&two, cx);
    act(&two, Leave(B.into()), &two.b, cx);
    let after = net_of(&two.app, two.console, cx);
    assert!(
        after != two.b,
        "the console stayed on the network forgotten"
    );
    assert_eq!(chain_of(&after, cx), "");
    let screen = (after.screen).read_with(cx, |screen, _| *screen.get());
    assert_eq!(screen, Screen::Connect);
    let held = (two.app.nets).read_with(cx, |nets, _| nets.held().contains(&two.b));
    assert!(!held, "B's Net outlived the device forgetting B");
}

#[gpui_kit::test]
fn a_networks_page_opened_from_settings_brings_the_console_forward(cx: &mut TestAppContext) {
    use super::{Raised, SettingsPage};
    use std::cell::RefCell;
    use std::rc::Rc;
    let (app, console, a) = on_a("nets-page", cx);
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
    app.windows.update(cx, |windows, cx| {
        windows.open_settings(Some(SettingsPage::Networks), cx)
    });
    cx.run_until_parked();
    let raised = Rc::new(RefCell::new(Vec::new()));
    let heard = raised.clone();
    let _hears = cx.update(|cx| {
        cx.subscribe(&app.windows, move |_, raised: &Raised, _| {
            heard.borrow_mut().push(raised.window)
        })
    });
    (app.windows).update(cx, |windows, cx| {
        windows.open_place("nets-page", None, &a, cx)
    });
    cx.run_until_parked();
    assert_eq!(raised.borrow().last(), Some(&console), "behind Settings");
}

#[gpui_kit::test]
fn a_networks_page_opened_from_settings_over_the_console_is_in_sight(cx: &mut TestAppContext) {
    use super::{Overlay, SettingsPage};
    use ducktape_host::contract::testing::{TestHost, host_for_test};
    let (app, console, a) = on_a("nets-page", cx);
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
    host_for_test(TestHost::OverCurrent);
    app.windows.update(cx, |windows, cx| {
        windows.open_settings(Some(SettingsPage::Networks), cx)
    });
    cx.run_until_parked();
    let over = |cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, cx| {
            let own = windows.own(console).expect("the console");
            *own.overlays.read(cx).get()
        })
    };
    let settings = Overlay::Settings(SettingsPage::Networks);
    assert_eq!(over(cx), Some(settings), "Settings lies over the desk");
    app.windows.update(cx, |windows, cx| {
        windows.open_place("nets-page", None, &a, cx)
    });
    cx.run_until_parked();
    assert_eq!(over(cx), None, "Settings covers what its row opened");
}

#[gpui_kit::test]
fn settings_follows_the_console_through_a_parked_console(cx: &mut TestAppContext) {
    let two = two("nets-settings-view", cx);
    two.app.windows.update(cx, |windows, cx| {
        windows.open_settings(Some(super::SettingsPage::About), cx)
    });
    cx.run_until_parked();
    let nets = |cx: &TestAppContext| {
        two.app.windows.read_with(cx, |windows, _| {
            let kind = WindowKind::View(crate::ui::layout::Content::Settings);
            let settings = (windows.by_window().values())
                .find(|own| own.kind == kind)
                .expect("a Settings window");
            (settings.net.clone(), windows.home().clone())
        })
    };
    let (shown, home) = nets(cx);
    assert!(
        home == two.b && shown == two.b,
        "Settings opens on B, the console's"
    );
    two.app
        .windows
        .update(cx, |windows, cx| windows.open_apart(A.into(), cx));
    cx.run_until_parked();
    let (shown, home) = nets(cx);
    assert!(home == two.a, "A's console came forward and B's was parked");
    assert!(shown == two.a, "Settings followed the console to A");
    two.app
        .windows
        .update(cx, |windows, cx| windows.switch(B.into(), cx));
    cx.run_until_parked();
    let (shown, home) = nets(cx);
    assert!(home == two.b, "B's parked console came back to the front");
    assert!(shown == two.b, "Settings followed it back to B");
}

#[gpui_kit::test]
fn connect_from_a_console_bound_to_another_network_opens_the_network_at_that_node(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    let at = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.)));
    let console = app.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, Some(at), None, cx)
    });
    cx.run_until_parked();
    let on_a = source(|_| Ok(node("nets-a", 1))).0;
    app.session.update(cx, |session, cx| {
        session.connect_through(A.into(), on_a, cx)
    });
    cx.run_until_parked();
    let bound = net_of(&app, console, cx).session;
    bound.update(cx, |session, cx| session.set_endpoint(B.into(), cx));
    let on_b = source(|_| Ok(node("nets-b", 1))).0;
    app.windows.update(cx, |windows, cx| {
        windows.connect_typed_through(&bound, on_b, cx)
    });
    cx.run_until_parked();
    let reached = net_of(&app, console, cx);
    assert_eq!(
        chain_of(&reached, cx),
        crate::runtime::chain_of(&node("nets-b", 1)),
        "Connect from a console on A did not open B"
    );
}

#[gpui_kit::test]
fn a_console_opens_while_the_one_in_front_asks_about_opening_at_login(cx: &mut TestAppContext) {
    use ducktape_host::contract::testing::login_item_for_test;
    use ducktape_host::session::NodeRun;
    login_item_for_test(true);
    let (app, first, _) = on_a("org/chat", cx);
    let running = NodeRun::Running {
        address: A.into(),
        refused: None,
    };
    app.shared.common.local_nodes.update(cx, |nodes, cx| {
        nodes.seed("node-a".into(), ("nets-a".into(), 1), running, cx)
    });
    cx.run_until_parked();
    let asks = |key: WindowKey, cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, cx| {
            let own = windows.own(key).expect("its window");
            own.overlay.read(cx).get().login_ask
        })
    };
    assert!(asks(first, cx), "a node runs here and nothing was asked");
    let may_be_covered = |key: WindowKey, cx: &TestAppContext| {
        app.windows.read_with(cx, |windows, cx| {
            let own = windows.own(key).expect("its window");
            own.overlay.read(cx).get().question_may_be_covered
        })
    };
    assert!(!may_be_covered(first, cx), "it is the app's only window");
    let second = app.windows.update(cx, |windows, cx| {
        windows.open(WindowKind::Console, None, None, cx)
    });
    cx.run_until_parked();
    assert_eq!((asks(first, cx), asks(second, cx)), (false, true));
    assert!(may_be_covered(second, cx), "asked before it was in front");
    login_item_for_test(false);
}

fn is_open(app: &Entities, chain: &str, cx: &TestAppContext) -> bool {
    app.nets
        .read_with(cx, |nets, _| nets.open_in_front_order())
        .iter()
        .any(|open| open == chain)
}

#[gpui_kit::test]
fn a_network_the_console_left_with_no_window_of_its_own_stays_closed(cx: &mut TestAppContext) {
    let (app, console, a) = on_a("nets-left-view", cx);
    cx.run_until_parked();
    let chain_a = chain_of(&a, cx);
    assert!(
        is_open(&app, &chain_a, cx),
        "A shown in the console is not open"
    );
    let b = to_b(&app, console, cx);
    assert!(b != a, "the console did not reach B");
    assert!(
        !is_open(&app, &chain_a, cx),
        "A stays open with no window of its own"
    );
}

#[gpui_kit::test]
fn a_network_the_console_left_stays_open_while_its_popout_shows(cx: &mut TestAppContext) {
    let two = two("nets-left-popout", cx);
    let chain_a = chain_of(&two.a, cx);
    assert!(
        is_open(&two.app, &chain_a, cx),
        "A closed with its pop-out still showing"
    );
    let handle = (two.app.windows).read_with(cx, |windows, _| windows.handles()[&two.popped]);
    cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    cx.run_until_parked();
    assert!(
        !is_open(&two.app, &chain_a, cx),
        "A stays open with its last window closed"
    );
}

fn rpc_of(net: &Net, cx: &TestAppContext) -> String {
    net.session
        .read_with(cx, |session, _| session.get().connected_rpc.clone())
}

fn nets_held(app: &Entities, cx: &TestAppContext) -> usize {
    app.nets.read_with(cx, |nets, _| nets.held().len())
}

#[gpui_kit::test]
fn a_network_is_added_at_the_address_typed_for_it_alone(cx: &mut TestAppContext) {
    const TYPED: &str = "http://127.0.0.1:3";
    let two = two("nets-add-address", cx);
    let address = |cx: &mut TestAppContext| {
        let added = added(&two, cx);
        let session = net_of(&two.app, added, cx).session;
        let address = session.read_with(cx, |session, _| session.get().endpoint.clone());
        (session, address)
    };
    let (session, stands) = address(cx);
    assert_eq!(stands, "", "the address of a network this device is on");
    session.update(cx, |session, cx| session.set_endpoint(TYPED.into(), cx));
    assert_eq!(
        address(cx).1,
        TYPED,
        "Add a workspace… took back what was typed"
    );
}

#[gpui_kit::test]
fn adding_another_node_of_a_network_held_moves_its_one_net_there(cx: &mut TestAppContext) {
    const A2: &str = "http://127.0.0.1:3";
    let two = two("nets-add-node", cx);
    let held = nets_held(&two.app, cx);
    let added = added(&two, cx);
    let typed = net_of(&two.app, added, cx).session;
    typed.update(cx, |session, cx| session.set_endpoint(A2.into(), cx));
    let on_a = source(|_| Ok(node("nets-a", 1))).0;
    two.app.windows.update(cx, |windows, cx| {
        windows.connect_typed_through(&typed, on_a, cx)
    });
    cx.run_until_parked();
    assert!(
        net_of(&two.app, added, cx) == two.a,
        "A's own Net is not in the console it was added from"
    );
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's console left B"
    );
    assert_eq!(
        rpc_of(&two.a, cx),
        A2,
        "A's Net did not move to the node added"
    );
    assert_eq!(
        nets_held(&two.app, cx),
        held,
        "adding a node of A made another Net"
    );
}

#[gpui_kit::test]
fn switching_to_another_node_of_the_network_in_front_keeps_its_one_net(cx: &mut TestAppContext) {
    const B2: &str = "http://127.0.0.1:4";
    let two = two("nets-switch-node", cx);
    let held = nets_held(&two.app, cx);
    let on_b = source(|_| Ok(node("nets-b", 1))).0;
    two.app.windows.update(cx, |windows, cx| {
        windows.switch_through(B2.into(), on_b, cx)
    });
    cx.run_until_parked();
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "the console left B's Net"
    );
    assert_eq!(
        rpc_of(&two.b, cx),
        B2,
        "B's Net did not move to the node picked"
    );
    assert_eq!(
        nets_held(&two.app, cx),
        held,
        "another node of B made another Net"
    );
}

#[gpui_kit::test]
fn adding_a_network_keeps_the_one_it_left_connected_and_asks_the_new_node_once(
    cx: &mut TestAppContext,
) {
    const C: &str = "http://127.0.0.1:5";
    let two = two("nets-add-other", cx);
    let added = added(&two, cx);
    let typed = net_of(&two.app, added, cx).session;
    typed.update(cx, |session, cx| session.set_endpoint(C.into(), cx));
    let (on_c, asked) = source(|_| Ok(node("nets-c", 1)));
    two.app.windows.update(cx, |windows, cx| {
        windows.connect_typed_through(&typed, on_c, cx)
    });
    cx.run_until_parked();
    assert_eq!(
        chain_of(&net_of(&two.app, added, cx), cx),
        crate::runtime::chain_of(&node("nets-c", 1)),
        "the console it was added from did not reach C"
    );
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's console left B"
    );
    assert_eq!(asked.get(), 1, "C was asked for its status more than once");
    let held = (two.app.nets).read_with(cx, |nets, _| nets.held().contains(&two.b));
    assert!(held, "B's Net was dropped");
    assert_eq!(rpc_of(&two.b, cx), B, "B's Net left its node");
    let connected = two.b.session.read_with(cx, |session, _| {
        matches!(session.get().link, ducktape_host::session::Link::Connected)
    });
    assert!(connected, "B's Net is not connected");
}

#[gpui_kit::test]
fn switching_away_keeps_the_network_left_connected_and_switching_back_takes_up_its_one_net(
    cx: &mut TestAppContext,
) {
    let (app, console, a) = on_a("nets-switch-back", cx);
    let b = to_b(&app, console, cx);
    assert!(b != a, "the console did not leave A");
    let held = app.nets.read_with(cx, |nets, _| nets.held().contains(&a));
    assert!(held, "A's Net was dropped once no window showed it");
    let connected = a.session.read_with(cx, |session, _| {
        matches!(session.get().link, ducktape_host::session::Link::Connected)
    });
    assert!(connected, "A's Net is not connected");
    assert_eq!(rpc_of(&a, cx), A, "A's Net left its node");
    let nets = nets_held(&app, cx);
    let on_a = source(|_| Ok(node("nets-a", 1))).0;
    app.windows
        .update(cx, |windows, cx| windows.switch_through(A.into(), on_a, cx));
    cx.run_until_parked();
    assert!(
        net_of(&app, console, cx) == a,
        "switching back did not take up A's Net"
    );
    assert_eq!(nets_held(&app, cx), nets, "switching back made another Net");
}

const LEFT_SIDEBAR: &str = "nets-left-sidebar";

struct Left {
    app: Entities,
    console: WindowKey,
    a: Net,
    pane: u64,
    slotted: u64,
    seats: [Option<Entity<crate::runtime::Seat>>; 2],
}

fn hosted(app: &Entities, console: WindowKey, cx: &TestAppContext) -> Option<u64> {
    app.windows.read_with(cx, |windows, cx| {
        let sidebar = &windows.own(console).expect("the console").sidebar;
        sidebar.read(cx).hosted().map(|hosted| hosted.instance)
    })
}

fn seat_of(net: &Net, instance: u64, cx: &TestAppContext) -> Option<Entity<crate::runtime::Seat>> {
    net.seats.read_with(cx, |seats, _| seats.seat(instance))
}

fn hidden(net: &Net, instance: u64, cx: &TestAppContext) -> bool {
    let seat = seat_of(net, instance, cx).expect("its seat");
    seat.read_with(cx, |seat, _| seat.placed().hidden)
}

fn left_in_place(program: &'static str, cx: &mut TestAppContext) -> Left {
    let (app, console, a) = on_a(program, cx);
    list(&a, &[program, LEFT_SIDEBAR], cx);
    app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
    bind_the_sidebar(&a, LEFT_SIDEBAR, cx);
    cx.run_until_parked();
    let pane = desk_of(&app, console, cx).read_with(cx, |desk, _| desk.get().panes[0].instance);
    let slotted = hosted(&app, console, cx).expect("A's sidebar in the slot");
    let seats = [pane, slotted].map(|instance| seat_of(&a, instance, cx));
    assert!(
        seats.iter().all(Option::is_some),
        "A's views were not seated"
    );
    to_b(&app, console, cx);
    Left {
        app,
        console,
        a,
        pane,
        slotted,
        seats,
    }
}

fn assert_nothing_is_beneath(left: &Left, cx: &TestAppContext) {
    for instance in [left.pane, left.slotted] {
        assert!(
            seat_of(&left.a, instance, cx).is_none(),
            "a view of A outlived what held it"
        );
    }
    let beneath = (left.app.windows).read_with(cx, |windows, _| {
        windows.seatings().iter().any(|seating| seating.covered)
    });
    assert!(!beneath, "A is still held beneath a window");
}

fn back_to_a(left: &Left, cx: &mut TestAppContext) {
    let on_a = source(|_| Ok(node("nets-a", 1))).0;
    left.app
        .windows
        .update(cx, |windows, cx| windows.switch_through(A.into(), on_a, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_network_left_in_its_window_keeps_its_views_open_and_comes_back_as_it_was(
    cx: &mut TestAppContext,
) {
    use ducktape_host::session::SeatsEvent;
    let left = left_in_place("nets-left-open", cx);
    let instances = [left.pane, left.slotted];
    let seats = |cx: &TestAppContext| instances.map(|instance| seat_of(&left.a, instance, cx));
    assert!(
        seats(cx) == left.seats,
        "A's views were closed as the console went to B"
    );
    assert!(
        instances
            .iter()
            .all(|instance| hidden(&left.a, *instance, cx)),
        "A's views are drawn over B"
    );
    let slotted = slot::seated_instances().contains(&(LEFT_SIDEBAR, left.slotted));
    assert!(slotted, "A's sidebar left its slot");
    left.a.seats.update(cx, |_, cx| {
        cx.emit(SeatsEvent::Title(left.pane, "Renamed meanwhile".into()));
        cx.emit(SeatsEvent::Turned(left.pane));
    });
    cx.run_until_parked();

    back_to_a(&left, cx);
    let (pane, title) = desk_of(&left.app, left.console, cx).read_with(cx, |desk, _| {
        let pane = &desk.get().panes[0];
        (pane.instance, pane.title().map(str::to_owned))
    });
    assert_eq!(pane, left.pane, "A came back with another pane");
    assert_eq!(hosted(&left.app, left.console, cx), Some(left.slotted));
    assert_eq!(title.as_deref(), Some("Renamed meanwhile"));
    assert!(seats(cx) == left.seats, "A's views were opened again");
    assert!(
        instances
            .iter()
            .all(|instance| !hidden(&left.a, *instance, cx)),
        "A's views stayed hidden"
    );
    let active = (left.app.windows).read_with(cx, |windows, _| windows.active());
    assert_eq!(active, Some("nets-left-open"));
}

/// Asked over B, the card would have its reader approve what a view of A does.
#[gpui_kit::test]
fn a_card_of_a_network_left_in_its_window_waits_until_it_comes_back(cx: &mut TestAppContext) {
    use crate::runtime::consent;
    let left = left_in_place("nets-left-asks", cx);
    let askers = [("nets-left-asks", left.pane), (LEFT_SIDEBAR, left.slotted)];
    let _told = askers.map(|(program, instance)| {
        consent::queue(program, instance, Default::default()).expect("queued")
    });
    let waits = || -> Vec<u64> {
        let askers = consent::askers().into_iter();
        askers.map(|asker| asker.ask).collect()
    };
    let asked = waits();
    let shown = |cx: &TestAppContext| {
        (left.app.windows).read_with(cx, |windows, cx| {
            let own = windows.own(left.console).expect("the console");
            own.overlays.read(cx).asking()
        })
    };
    (left.app.windows).update(cx, |windows, cx| windows.sync_consent(cx));
    cx.run_until_parked();
    assert_eq!(shown(cx), None, "a view of A asks over B");
    assert_eq!(waits(), asked, "refused for no one having seen it");

    back_to_a(&left, cx);
    assert_eq!(shown(cx), Some(asked[0]), "A came back and does not ask");
    to_b(&left.app, left.console, cx);
    assert_eq!(shown(cx), None, "the card stayed as the console left A");
    assert_eq!(waits(), asked, "leaving A answered it");
}

/// A call in a pane goes on and a message half written stays, since neither view is closed.
#[gpui_kit::test]
fn another_networks_notice_leaves_the_views_of_the_one_in_front_open(cx: &mut TestAppContext) {
    let left = left_in_place("nets-notice-left-open", cx);
    let b = net_of(&left.app, left.console, cx);
    sign_in_done(&b, cx);
    list(&b, &[LINKED], cx);
    back_to_a(&left, cx);
    let instances = [left.pane, left.slotted];
    let seats = |cx: &TestAppContext| instances.map(|instance| seat_of(&left.a, instance, cx));

    banner(&left.app, &chain_of(&b, cx), "default", cx);
    assert!(
        in_front(&left.app, cx) == (Some(left.console), b.clone()),
        "the window in front did not switch to B"
    );
    assert!(shows_linked_in(&left.app, left.console, &b, cx));
    assert!(seats(cx) == left.seats, "the notice closed A's views");

    back_to_a(&left, cx);
    assert_eq!(holder(&left.app, left.pane, cx), left.console);
    assert_eq!(hosted(&left.app, left.console, cx), Some(left.slotted));
    assert!(seats(cx) == left.seats, "A's views were opened again");
}

#[gpui_kit::test]
fn a_network_back_in_its_window_is_the_one_in_front_to_the_notification_centre(
    cx: &mut TestAppContext,
) {
    use crate::runtime::notify::{Permission, Settings};
    use view_wire::methods::{Delivery, Notification};
    const PROGRAM: &str = "nets-left-front";
    let left = left_in_place(PROGRAM, cx);
    let handle = (left.app.windows).read_with(cx, |windows, _| windows.handles()[&left.console]);
    cx.update(|cx| handle.update(cx, |_, window, _| window.activate_window()))
        .unwrap();
    cx.run_until_parked();
    let chain = chain_of(&left.a, cx);
    let settings = Settings {
        banners: true,
        in_front: false,
        views: Default::default(),
        other_network: Default::default(),
        unasked: Some(Permission::Allow),
    };
    let center = left.app.common.center.clone();
    let posted = |title: &str| {
        let post = Notification {
            title: title.into(),
            body: "b".into(),
            ..Default::default()
        };
        (center.lock())
            .post(&chain, &settings, PROGRAM, "Left", post, 0)
            .0
    };
    assert_eq!(
        posted("while B is shown"),
        Delivery::Banner,
        "A was taken for the network in front beneath B"
    );
    back_to_a(&left, cx);
    assert_eq!(
        posted("once A is back"),
        Delivery::Logged,
        "a banner came over the view of A it is about"
    );
}

#[gpui_kit::test]
fn closing_the_window_ends_the_views_left_beneath(cx: &mut TestAppContext) {
    let left = left_in_place("nets-left-closed", cx);
    let handle = (left.app.windows).read_with(cx, |windows, _| windows.handles()[&left.console]);
    cx.update(|cx| handle.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    cx.run_until_parked();
    assert_nothing_is_beneath(&left, cx);
}

#[gpui_kit::test]
fn forgetting_a_network_ends_its_views_left_beneath(cx: &mut TestAppContext) {
    let left = left_in_place("nets-left-forgotten", cx);
    (left.app.windows).update(cx, |windows, cx| windows.forget_every_network(cx));
    cx.run_until_parked();
    assert_nothing_is_beneath(&left, cx);
}

#[gpui_kit::test]
fn leaving_a_network_ends_its_views_left_beneath(cx: &mut TestAppContext) {
    let left = left_in_place("nets-left-disconnected", cx);
    let session = left.a.session.clone();
    session.update(cx, |session, cx| session.disconnect(cx));
    cx.run_until_parked();
    assert_nothing_is_beneath(&left, cx);
}

#[gpui_kit::test]
fn a_window_for_each_view_leaves_no_network_beneath_another(cx: &mut TestAppContext) {
    let left = left_in_place("nets-left-separate", cx);
    left.app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    assert_nothing_is_beneath(&left, cx);
}

#[gpui_kit::test]
fn a_network_left_beneath_another_moves_whole_into_a_window_of_its_own(cx: &mut TestAppContext) {
    let left = left_in_place("nets-left-apart", cx);
    left.app
        .windows
        .update(cx, |windows, cx| windows.open_apart(A.into(), cx));
    cx.run_until_parked();
    let own = (left.app.windows)
        .read_with(cx, |windows, _| windows.console())
        .expect("a console in front");
    assert_ne!(own, left.console, "B's window was taken for A");
    assert_eq!(holder(&left.app, left.pane, cx), own);
    assert_eq!(hosted(&left.app, own, cx), Some(left.slotted));
    for (instance, before) in [left.pane, left.slotted].into_iter().zip(&left.seats) {
        assert!(
            seat_of(&left.a, instance, cx) == *before,
            "a view of A was opened again"
        );
        assert!(!hidden(&left.a, instance, cx), "a view of A stayed hidden");
    }
}

#[gpui_kit::test]
fn a_view_left_beneath_another_network_opens_nothing_over_it(cx: &mut TestAppContext) {
    use ducktape_host::session::SeatsEvent;
    let left = left_in_place("nets-left-asks", cx);
    let link = format!("duck://{}/chat/general", chain_of(&left.a, cx));
    let windows = keys(&left.app, cx);
    left.a.seats.update(cx, |_, cx| {
        cx.emit(SeatsEvent::OpenLink("nets-left-asks", left.pane, link))
    });
    cx.run_until_parked();
    assert_eq!(keys(&left.app, cx), windows, "a window of A's opened");
    let front = (left.app.windows).read_with(cx, |windows, _| windows.console());
    assert_eq!(front, Some(left.console), "B's console lost the front");
    assert!(
        net_of(&left.app, left.console, cx) != left.a,
        "B's console went to A"
    );
}

#[gpui_kit::test]
fn a_network_the_device_forgets_lets_its_net_go(cx: &mut TestAppContext) {
    let (app, console, a) = on_a("nets-forget", cx);
    to_b(&app, console, cx);
    app.windows
        .update(cx, |windows, cx| windows.forget_every_network(cx));
    cx.run_until_parked();
    let held = app.nets.read_with(cx, |nets, _| nets.held().contains(&a));
    assert!(!held, "A's Net outlived the device forgetting A");
}

#[gpui_kit::test]
fn nets_keep_a_network_the_device_keeps_whatever_the_windows_show(cx: &mut TestAppContext) {
    let (app, console, a) = on_a("nets-kept", cx);
    let b = to_b(&app, console, cx);
    let held = app.nets.read_with(cx, |nets, _| nets.held());
    assert!(held.contains(&a), "A's Net went with the windows");
    assert!(held.contains(&b), "the console's Net was let go");
    app.windows
        .update(cx, |windows, cx| windows.forget_every_network(cx));
    cx.run_until_parked();
    let held = app.nets.read_with(cx, |nets, _| nets.held());
    assert!(
        !held.contains(&a),
        "A's Net outlived the device forgetting A"
    );
}

#[gpui_kit::test]
fn adding_a_network_opens_connect_in_a_console_of_its_own_and_every_window_stays(
    cx: &mut TestAppContext,
) {
    let two = two("nets-add-beside", cx);
    let before = keys(&two.app, cx);
    let added = added(&two, cx);
    assert_ne!(added, two.console, "adding a network took B's console");
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's console left B"
    );
    assert!(
        net_of(&two.app, two.popped, cx) == two.a,
        "A's pop-out left A"
    );
    let after = keys(&two.app, cx);
    let kept = before.iter().all(|key| after.contains(key));
    assert!(kept, "a window closed as a network was added");
    let fresh = net_of(&two.app, added, cx);
    assert_eq!(
        chain_of(&fresh, cx),
        "",
        "the added console stands on a network"
    );
    let connect = (fresh.screen).read_with(cx, |screen, _| *screen.get() != Screen::Desk);
    assert!(connect, "the added console does not show Connect");
}

#[gpui_kit::test]
fn closing_the_added_console_leaves_every_network_as_it_was(cx: &mut TestAppContext) {
    let two = two("nets-add-closed", cx);
    let held = nets_held(&two.app, cx);
    let added = added(&two, cx);
    cx.update(|cx| super::windows::close(&two.app.windows, added, cx));
    cx.run_until_parked();
    let (front, home) =
        (two.app.windows).read_with(cx, |windows, _| (windows.console(), windows.home().clone()));
    assert_eq!(
        front,
        Some(two.console),
        "B's console is not in front again"
    );
    assert!(home == two.b, "the network in front is not B");
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's console left B"
    );
    assert_eq!(
        nets_held(&two.app, cx),
        held,
        "the Net the closed console stood on is still held"
    );
}

#[gpui_kit::test]
fn a_network_the_added_console_reaches_behind_another_brings_it_forward(cx: &mut TestAppContext) {
    const C: &str = "http://127.0.0.1:5";
    let two = two("nets-add-parked", cx);
    let added = added(&two, cx);
    let fresh = net_of(&two.app, added, cx);
    (two.app.windows).update(cx, |windows, cx| windows.open_apart(B.into(), cx));
    cx.run_until_parked();
    let front = (two.app.windows).read_with(cx, |windows, _| windows.console());
    assert_eq!(front, Some(two.console), "B's console did not come forward");
    let on_c = source(|_| Ok(node("nets-c", 1))).0;
    (fresh.session).update(cx, |session, cx| session.identify(C.into(), on_c, cx));
    cx.run_until_parked();
    let front = (two.app.windows).read_with(cx, |windows, _| windows.console());
    assert_eq!(
        front,
        Some(added),
        "the added console stayed behind as its network answered"
    );
    assert_eq!(
        chain_of(&net_of(&two.app, added, cx), cx),
        crate::runtime::chain_of(&node("nets-c", 1)),
        "the added console did not reach C"
    );
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's console left B"
    );
}

#[gpui_kit::test]
fn picking_a_network_with_its_own_console_from_the_added_console_closes_it(
    cx: &mut TestAppContext,
) {
    let two = two("nets-add-pick", cx);
    let held = nets_held(&two.app, cx);
    let added = added(&two, cx);
    (two.app.windows).update(cx, |windows, cx| windows.switch(B.into(), cx));
    cx.run_until_parked();
    let front = (two.app.windows).read_with(cx, |windows, _| windows.console());
    assert_eq!(
        front,
        Some(two.console),
        "B's own console did not come forward"
    );
    let open = keys(&two.app, cx).contains(&added);
    assert!(!open, "the added console stayed open with nothing to add");
    assert_eq!(
        nets_held(&two.app, cx),
        held,
        "the Net the added console stood on is still held"
    );
}

const LINKED: &str = "nets-linked-view";

fn list(net: &Net, programs: &[&str], cx: &mut TestAppContext) {
    let roster = crate::runtime::Roster::listing(programs);
    (net.rail).update(cx, |rail, cx| rail.read_off(roster, cx));
    cx.run_until_parked();
}

fn showing(app: &Entities, program: &str, cx: &TestAppContext) -> Vec<(WindowKey, Net, u64)> {
    (app.windows).read_with(cx, |windows, cx| {
        let shown = windows.by_window().iter().flat_map(|(key, own)| {
            let panes = own.desk.read(cx).get().panes.iter();
            let on = panes.filter(|pane| pane.program() == Some(program));
            on.map(|pane| (*key, own.net.clone(), pane.instance))
                .collect::<Vec<_>>()
        });
        shown.collect()
    })
}

fn size_of(
    app: &Entities,
    key: WindowKey,
    cx: &mut TestAppContext,
) -> gpui_kit::Size<gpui_kit::Pixels> {
    let handle = (app.windows).read_with(cx, |windows, _| windows.handles()[&key]);
    cx.update(|cx| handle.update(cx, |_, window, _| window.bounds().size))
        .expect("an open window")
}

fn pressed(two: &Two, event: ducktape_host::session::SeatsEvent, cx: &mut TestAppContext) {
    (two.a.seats).update(cx, |_, cx| cx.emit(event));
    cx.run_until_parked();
}

const ASKER: &str = "nets-link-asker";

fn opens_on_its_own_network(
    press: fn(u64, String) -> ducktape_host::session::SeatsEvent,
    cx: &mut TestAppContext,
) {
    let two = two(ASKER, cx);
    list(&two.a, &[ASKER, LINKED], cx);
    list(&two.b, &[ASKER, LINKED], cx);
    let link = format!("duck://{LINKED}/room/7");
    pressed(&two, press(two.instance, link), cx);
    let shown = showing(&two.app, LINKED, cx);
    let [(_, on, instance)] = &shown[..] else {
        panic!("it opened in {} windows", shown.len());
    };
    assert!(*on == two.a, "it opened on the network in front");
    assert_eq!(
        crate::runtime::take_route(&two.a.network, LINKED, *instance).as_deref(),
        Some("room/7"),
        "A's view was not handed the route"
    );
    assert!(
        net_of(&two.app, two.console, cx) == two.b,
        "B's window left B"
    );
}

#[gpui_kit::test]
fn a_short_link_pressed_in_a_window_of_a_network_behind_opens_on_that_network(
    cx: &mut TestAppContext,
) {
    use ducktape_host::session::SeatsEvent;
    opens_on_its_own_network(|asker, link| SeatsEvent::OpenLink(ASKER, asker, link), cx);
}

#[gpui_kit::test]
fn a_link_with_its_origin_pressed_behind_opens_on_that_network(cx: &mut TestAppContext) {
    use ducktape_host::session::SeatsEvent;
    let press = |asker, link| SeatsEvent::OpenLinkFrom(ASKER, asker, link, 3);
    opens_on_its_own_network(press, cx);
}

#[gpui_kit::test]
fn a_link_opened_in_a_window_from_behind_opens_on_that_network(cx: &mut TestAppContext) {
    use ducktape_host::session::SeatsEvent;
    opens_on_its_own_network(|asker, link| SeatsEvent::OpenWindow(ASKER, asker, link), cx);
}

#[gpui_kit::test]
fn a_link_opened_in_a_pane_from_behind_opens_on_that_network(cx: &mut TestAppContext) {
    use ducktape_host::session::SeatsEvent;
    let press = |asker, link| SeatsEvent::OpenPane(ASKER, asker, link);
    opens_on_its_own_network(press, cx);
}

#[gpui_kit::test]
fn a_link_opened_aside_from_behind_opens_on_that_network(cx: &mut TestAppContext) {
    use ducktape_host::session::SeatsEvent;
    opens_on_its_own_network(|asker, link| SeatsEvent::OpenAside(ASKER, asker, link), cx);
}

#[gpui_kit::test]
fn a_link_only_the_asking_network_lists_opens_there(cx: &mut TestAppContext) {
    use ducktape_host::session::SeatsEvent;
    const ASKER: &str = "nets-link-lone-asker";
    let two = two(ASKER, cx);
    list(&two.a, &[ASKER, LINKED], cx);
    list(&two.b, &[ASKER], cx);
    let link = format!("duck://{LINKED}/room/7");
    pressed(&two, SeatsEvent::OpenLink(ASKER, two.instance, link), cx);
    let on_a = (showing(&two.app, LINKED, cx).iter()).any(|(_, on, _)| *on == two.a);
    assert!(on_a, "the link opened nothing");
    let said = (two.app.toast).read_with(cx, |toast, _| toast.standing().clone());
    assert!(
        said.is_empty(),
        "the link was refused by the network in front"
    );
}

#[gpui_kit::test]
fn a_network_that_finishes_signing_in_behind_comes_forward_as_a_desk(cx: &mut TestAppContext) {
    use crate::shell::layers::LAUNCHER_SIZE;
    let launcher = size(px(LAUNCHER_SIZE.0), px(LAUNCHER_SIZE.1));
    let two = two("nets-signed-behind", cx);
    let added = added(&two, cx);
    let fresh = net_of(&two.app, added, cx);
    (two.app.windows).update(cx, |windows, cx| windows.open_apart(B.into(), cx));
    cx.run_until_parked();
    assert_eq!(size_of(&two.app, added, cx), launcher);
    let desk = size_of(&two.app, two.console, cx);

    (fresh.screen).update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    cx.run_until_parked();
    let front = (two.app.windows).read_with(cx, |windows, _| windows.console());
    assert_eq!(front, Some(two.console), "it took the front by itself");
    assert_ne!(
        size_of(&two.app, added, cx),
        launcher,
        "its window draws the desk at the launcher's size"
    );
    let handle = (two.app.windows).read_with(cx, |windows, _| windows.handles()[&added]);
    cx.update(|cx| handle.update(cx, |_, window, _| window.activate_window()))
        .expect("its window");
    cx.run_until_parked();
    let front = (two.app.windows).read_with(cx, |windows, _| windows.console());
    assert_eq!(front, Some(added), "a click did not bring it forward");
    assert_ne!(size_of(&two.app, added, cx), launcher);

    (two.b.screen).update(cx, |screen, cx| _ = screen.set(Screen::Connect, cx));
    cx.run_until_parked();
    assert_eq!(
        size_of(&two.app, two.console, cx),
        launcher,
        "a network locked behind keeps its desk's size, {desk:?}"
    );
}

#[gpui_kit::test]
fn a_network_already_answering_is_gone_to_from_the_address_step(cx: &mut TestAppContext) {
    let two = two("nets-gone-to", cx);
    let to_connect = |cx: &mut TestAppContext| {
        (two.b.screen).update(cx, |screen, cx| _ = screen.set(Screen::Connect, cx));
        assert!(
            to_b(&two.app, two.console, cx) == two.b,
            "B got a second Net"
        );
        two.b.screen.read_with(cx, |screen, _| *screen.get())
    };
    assert_ne!(to_connect(cx), Screen::Connect, "its key is not opened yet");
    (two.b.account).update(cx, |account, _| {
        account
            .seat()
            .answer_open(Ok(Some(super::account_tests::key(0xcd))))
    });
    cx.run_until_parked();
    assert_ne!(to_connect(cx), Screen::Connect, "its key is open");
}

#[gpui_kit::test]
fn a_network_that_finishes_signing_in_stays_in_front_in_separate_windows(cx: &mut TestAppContext) {
    let two = two("nets-signed-headless", cx);
    two.app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
    let added = added(&two, cx);
    let fresh = net_of(&two.app, added, cx);
    (fresh.screen).update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    cx.run_until_parked();
    let home = (two.app.windows).read_with(cx, |windows, _| windows.home().clone());
    assert!(home == fresh, "the network signed in gave the front away");
    let held = (two.app.nets).read_with(cx, |nets, _| nets.held().contains(&fresh));
    assert!(held, "the network signed in was let go");
}

#[gpui_kit::test]
fn a_device_is_added_on_the_network_of_the_window_that_asks(cx: &mut TestAppContext) {
    use super::Overlay;
    use ducktape_host::session::SeatsEvent;
    use view_wire::methods::Place;
    const ASKER: &str = "nets-device-asker";
    let two = two(ASKER, cx);
    pressed(
        &two,
        SeatsEvent::Show(ASKER, two.instance, Place::AddDevice),
        cx,
    );
    let asked: Vec<Net> = (two.app.windows).read_with(cx, |windows, cx| {
        let open = windows.by_window().values();
        open.filter(|own| *own.overlays.read(cx).get() == Some(Overlay::Approve))
            .map(|own| own.net.clone())
            .collect()
    });
    assert!(
        matches!(&asked[..], [net] if *net == two.a),
        "Add a device opened on the network in front"
    );
}

fn visiting(two: &Two, link: &str, cx: &mut TestAppContext) -> Net {
    const C: &str = "http://127.0.0.1:6";
    (two.b.screen).update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    let guest = two.b.account.read_with(cx, |account, _| {
        let key = super::account_tests::key(0xcd);
        account.seat().answer_open(Ok(Some(key)));
        crate::runtime::Guest {
            home_seat: account.seat().clone(),
            to: Default::default(),
            link: 1,
            peer: 1,
            account: 20,
        }
    });
    let before = (two.app.nets).read_with(cx, |nets, _| nets.held());
    two.app.windows.update(cx, |windows, cx| {
        windows.enter_as_guest(
            guest,
            &windows.home().clone(),
            C.into(),
            "ada".into(),
            link.into(),
            cx,
        )
    });
    cx.run_until_parked();
    let held = (two.app.nets).read_with(cx, |nets, _| nets.held());
    (held.into_iter().find(|net| !before.contains(net))).expect("the visit's Net")
}

fn unread_on_b(two: &Two, cx: &mut TestAppContext) {
    (two.b.screen).update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    cx.run_until_parked();
    let on_its_desk = two
        .b
        .screen
        .read_with(cx, |screen, _| *screen.get() == Screen::Desk);
    let connected = (two.b.session).read_with(cx, |session, _| {
        let state = session.get();
        state.connected && !state.connecting
    });
    let home = (two.app.windows).read_with(cx, |windows, _| windows.home().clone());
    assert!(
        on_its_desk && connected && home == two.b,
        "B is not in front, signed in"
    );
    (two.b.rail).update(cx, |rail, cx| rail.set_badge(LINKED, 1, cx));
    cx.run_until_parked();
}

fn link_to_c() -> String {
    let there = crate::runtime::chain_of(&node("nets-c", 1));
    ducklink::mint(&there, LINKED, &["room"]).expect("a link")
}

#[gpui_kit::test]
fn a_visit_that_fails_ends_with_its_link(cx: &mut TestAppContext) {
    let two = two("nets-visit-fails", cx);
    list(&two.b, &[LINKED], cx);
    let held = nets_held(&two.app, cx);
    let visit = visiting(&two, &link_to_c(), cx);
    let down = source(|_| {
        Err(noded_client::Error::Transport(noded_client::words::own(
            "down",
        )))
    })
    .0;
    (visit.session).update(cx, |session, cx| {
        session.connect_through("http://127.0.0.1:6".into(), down, cx)
    });
    cx.run_until_parked();
    let toast = two.app.toast.clone();
    let said = toast.read_with(cx, |toast, _| toast.standing().clone());
    assert!(!said.is_empty(), "the visit failed without a word");
    assert_eq!(
        nets_held(&two.app, cx),
        held,
        "the visit's Net is still held"
    );
    toast.update(cx, |toast, cx| toast.dismiss(cx));
    unread_on_b(&two, cx);
    assert!(
        toast.read_with(cx, |toast, _| toast.standing().is_empty()),
        "an unread message took the visit's link up again"
    );
    assert!(showing(&two.app, LINKED, cx).is_empty());
}

#[gpui_kit::test]
fn a_visit_opens_its_link_where_it_lands_and_an_unread_message_meanwhile_starts_no_other(
    cx: &mut TestAppContext,
) {
    let two = two("nets-visit-lands", cx);
    list(&two.b, &[LINKED], cx);
    let visit = visiting(&two, &link_to_c(), cx);
    let held = nets_held(&two.app, cx);
    unread_on_b(&two, cx);
    assert_eq!(nets_held(&two.app, cx), held, "a second visit started");
    assert!(showing(&two.app, LINKED, cx).is_empty(), "it opened on B");
    let on_c = source(|_| Ok(node("nets-c", 1))).0;
    (visit.session).update(cx, |session, cx| {
        session.connect_through("http://127.0.0.1:6".into(), on_c, cx)
    });
    cx.run_until_parked();
    (visit.screen).update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    list(&visit, &[LINKED], cx);
    let shown = showing(&two.app, LINKED, cx);
    let landed = matches!(&shown[..], [(_, on, _)] if *on == visit);
    assert!(
        landed,
        "the visit's link did not open on the network visited"
    );
}

#[gpui_kit::test]
fn picking_another_network_ends_the_visit_under_way(cx: &mut TestAppContext) {
    let two = two("nets-visit-left", cx);
    let visit = visiting(&two, &link_to_c(), cx);
    let silent: ducktape_host::session::StatusSource =
        std::rc::Rc::new(|| Box::pin(futures::future::pending()));
    (two.app.windows).update(cx, |windows, cx| {
        windows.switch_through("http://127.0.0.1:7".into(), silent, cx)
    });
    cx.run_until_parked();
    let held = (two.app.nets).read_with(cx, |nets, _| nets.held().contains(&visit));
    assert!(!held, "the visit's Net is still held as shown");
}

#[gpui_kit::test]
fn a_founding_its_window_and_its_figure_go_over_to_the_network_it_made_at_once(
    cx: &mut TestAppContext,
) {
    use ducktape_host::session::{Founded, FoundingState, Identified, Stage};
    let (app, console, a) = on_a("nets-founds", cx);
    let opening = Stage::Opening(Founded {
        network: "nets-b".into(),
        endpoint: B.into(),
        steps: Vec::new(),
        stopped: None,
        missing: false,
    });
    let opening = FoundingState {
        stage: opening,
        ..FoundingState::default()
    };
    (a.founding).update(cx, |founding, cx| founding.seed(opening, cx));
    (a.screen).update(cx, |screen, cx| _ = screen.set(Screen::Founding, cx));
    cx.run_until_parked();
    let figure = |cx: &TestAppContext| {
        (app.windows).read_with(cx, |windows, cx| {
            let root = windows.root(console, cx);
            root.read(cx).launcher().read(cx).spin.entity_id()
        })
    };
    let stood = figure(cx);
    let (answers, _) = source(|_| Ok(node("nets-b", 1)));
    let answered = Identified::by(B.into(), answers, node("nets-b", 1));
    (a.founding).update(cx, |_, cx| cx.emit(answered));
    let b = net_of(&app, console, cx);
    assert!(b != a, "its window stayed on the network it left");
    let shown = b.screen.read_with(cx, |screen, _| *screen.get());
    assert_eq!(shown, Screen::Founding);
    assert_eq!(figure(cx), stood, "its figure began again");
}

fn drawn(app: &Entities, key: WindowKey, cx: &mut TestAppContext) {
    let handle = (app.windows).read_with(cx, |windows, _| windows.handles()[&key]);
    let mut native = VisualTestContext::from_window(handle, cx);
    native.update(|window, cx| {
        ducktape_host::render::draw_frame(window, cx);
        window.simulate_next_frame(cx);
    });
    native.run_until_parked();
    let measured = desk_of(app, key, cx).read_with(cx, |desk, _| desk.get().desk.is_some());
    assert!(measured, "its desk was not drawn");
}

fn separate_windows(two: &Two, cx: &mut TestAppContext) {
    (two.app.prefs).update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Headless, cx)
    });
    cx.run_until_parked();
}

fn in_a_console_of_its_own(two: &Two, node: &str, cx: &mut TestAppContext) -> WindowKey {
    (two.app.windows).update(cx, |windows, cx| windows.open_apart(node.into(), cx));
    cx.run_until_parked();
    (two.app.windows)
        .read_with(cx, |windows, _| windows.console())
        .expect("its console")
}

fn sign_in_done(net: &Net, cx: &mut TestAppContext) {
    (net.screen).update(cx, |screen, cx| _ = screen.set(Screen::Desk, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_desk_first_drawn_behind_opens_nothing_the_network_in_front_showed(cx: &mut TestAppContext) {
    let two = two("nets-seeded-behind", cx);
    sign_in_done(&two.b, cx);
    let added = added(&two, cx);
    let fresh = net_of(&two.app, added, cx);
    in_a_console_of_its_own(&two, B, cx);
    list(&two.b, &[LINKED], cx);
    (two.app.windows).update(cx, |windows, cx| {
        windows.open_view(&two.b, LINKED, None, cx)
    });
    cx.run_until_parked();
    assert_eq!(super::tests::active(&two.app, cx), Some(LINKED));
    sign_in_done(&fresh, cx);
    drawn(&two.app, added, cx);
    assert!(
        super::tests::programs(&two.app, added, cx).is_empty(),
        "it opened what the network in front showed"
    );
}

#[gpui_kit::test]
fn in_separate_windows_a_network_signed_in_behind_leaves_no_desk_window(cx: &mut TestAppContext) {
    let two = two("nets-settled-behind", cx);
    sign_in_done(&two.b, cx);
    separate_windows(&two, cx);
    let added = added(&two, cx);
    let fresh = net_of(&two.app, added, cx);
    (two.app.windows).update(cx, |windows, cx| windows.open_apart(B.into(), cx));
    cx.run_until_parked();
    assert!(keys(&two.app, cx).contains(&added), "its launcher went");
    sign_in_done(&fresh, cx);
    assert!(
        !keys(&two.app, cx).contains(&added),
        "an empty desk window stayed"
    );
    let home = (two.app.windows).read_with(cx, |windows, _| windows.home().clone());
    assert!(home == two.b, "it took the front by itself");
    let held = (two.app.nets).read_with(cx, |nets, _| nets.held().contains(&fresh));
    assert!(held, "the network signed in was let go");
}

#[gpui_kit::test]
fn separate_windows_have_one_control_center_for_every_network(cx: &mut TestAppContext) {
    let two = two("nets-settled-each", cx);
    sign_in_done(&two.b, cx);
    let on_a = in_a_console_of_its_own(&two, A, cx);
    in_a_console_of_its_own(&two, B, cx);
    separate_windows(&two, cx);
    let left = keys(&two.app, cx);
    let front = (two.app.windows).read_with(cx, |windows, _| windows.console());
    assert_eq!(front, Some(two.console), "the front network's went");
    assert!(!left.contains(&on_a), "a second control center stayed");
}

#[gpui_kit::test]
fn in_separate_windows_the_one_control_center_goes_to_the_network_asked_for(
    cx: &mut TestAppContext,
) {
    let two = two("nets-one-center", cx);
    sign_in_done(&two.a, cx);
    sign_in_done(&two.b, cx);
    separate_windows(&two, cx);
    let before = keys(&two.app, cx);
    let on_a = in_a_console_of_its_own(&two, A, cx);
    assert_eq!(on_a, two.console, "a second control center opened");
    assert!(net_of(&two.app, on_a, cx) == two.a);
    assert_eq!(
        keys(&two.app, cx),
        before,
        "a program's window came or went"
    );
    (two.app.windows).update(cx, |windows, cx| windows.bring(&two.b, cx));
    cx.run_until_parked();
    let still_on_a = net_of(&two.app, on_a, cx) == two.a;
    assert!(still_on_a, "a program picked on B moved it");
}

#[gpui_kit::test]
fn a_device_is_added_from_a_separate_window_while_another_network_signs_in(
    cx: &mut TestAppContext,
) {
    use super::Overlay;
    use ducktape_host::session::SeatsEvent;
    use view_wire::methods::Place;
    const ASKER: &str = "nets-device-apart";
    let two = two(ASKER, cx);
    separate_windows(&two, cx);
    pressed(
        &two,
        SeatsEvent::Show(ASKER, two.instance, Place::AddDevice),
        cx,
    );
    let asked = (two.app.windows).read_with(cx, |windows, cx| {
        (windows.by_window().values())
            .any(|own| own.net == two.a && *own.overlays.read(cx).get() == Some(Overlay::Approve))
    });
    assert!(asked, "Add a device opened nothing");
}

#[gpui_kit::test]
fn a_pop_out_goes_back_into_its_own_networks_console_behind(cx: &mut TestAppContext) {
    const VIEW: &str = "nets-popped-behind";
    let two = two(VIEW, cx);
    let on_a = in_a_console_of_its_own(&two, A, cx);
    in_a_console_of_its_own(&two, B, cx);
    (two.app.windows).update(cx, |windows, cx| windows.pop_in(two.popped, cx));
    cx.run_until_parked();
    assert_eq!(holder(&two.app, two.instance, cx), on_a);
}

#[gpui_kit::test]
fn a_sidebar_row_pressed_behind_opens_in_its_own_console(cx: &mut TestAppContext) {
    use ducktape_host::session::SeatsEvent;
    const SIDEBAR: &str = "nets-sidebar-behind";
    let two = two("nets-sidebar-behind-seed", cx);
    two.app.prefs.update(cx, |prefs, cx| {
        prefs.set_layout(crate::backend::Layout::Sidebar, cx)
    });
    bind_the_sidebar(&two.a, SIDEBAR, cx);
    let on_a = in_a_console_of_its_own(&two, A, cx);
    list(&two.a, &[SIDEBAR], cx);
    in_a_console_of_its_own(&two, B, cx);
    let hosted = (two.app.windows).read_with(cx, |windows, cx| {
        let slot = windows.own(on_a).expect("A's console").sidebar.read(cx);
        slot.hosted().expect("A's sidebar").instance
    });
    let link = format!("duck://{SIDEBAR}/room/7");
    pressed(&two, SeatsEvent::OpenLink(SIDEBAR, hosted, link), cx);
    let shown = showing(&two.app, SIDEBAR, cx);
    let [(key, _, instance)] = &shown[..] else {
        panic!("it opened in {} windows", shown.len());
    };
    assert_eq!(*key, on_a, "it opened in another console");
    assert_eq!(
        crate::runtime::take_route(&two.a.network, SIDEBAR, *instance).as_deref(),
        Some("room/7"),
        "its pane was not handed the route"
    );
}

#[gpui_kit::test]
fn a_guest_signs_in_on_the_network_it_visits_from(cx: &mut TestAppContext) {
    use ducktape_host::session::SeatsEvent;
    use view_wire::methods::Place;
    let two = two("nets-guest-signs-in", cx);
    let visit = visiting(&two, &link_to_c(), cx);
    let on_c = source(|_| Ok(node("nets-c", 1))).0;
    (visit.session).update(cx, |session, cx| {
        session.connect_through("http://127.0.0.1:6".into(), on_c, cx)
    });
    cx.run_until_parked();
    let home = |cx: &mut TestAppContext| {
        (two.app.windows).read_with(cx, |windows, _| windows.home().clone())
    };
    assert!(home(cx) == visit, "the visit did not land in the window");
    (two.b.account).update(cx, |account, cx| account.lock(cx));
    (visit.account).update(cx, |account, cx| account.seat_moved(cx));
    cx.run_until_parked();
    (visit.seats).update(cx, |_, cx| {
        cx.emit(SeatsEvent::Show(LINKED, 0, Place::Account))
    });
    cx.run_until_parked();
    assert!(home(cx) == two.b, "the visit's own network was asked");
    let asked = (two.b.screen).read_with(cx, |screen, _| {
        matches!(screen.get(), Screen::Unlock { .. })
    });
    assert!(asked, "the home network does not ask for its key");
}

#[gpui_kit::test]
fn each_network_held_hears_the_app_go_behind_and_come_back(cx: &mut TestAppContext) {
    use gpui_kit::AppLifecyclePhase::{Background, Foreground};
    let Two { app, a, b, .. } = two("nets-lifecycle", cx);
    let asked = [(a, "nets-a"), (b, "nets-b")].map(|(net, network)| {
        let (source, asked) = source(move |_| Ok(node(network, 1)));
        net.session.update(cx, |session, cx| {
            let connected = session.get().clone();
            session.seed_connected(connected, source, cx)
        });
        asked
    });
    for phase in [Background, Foreground] {
        app.nets.update(cx, |nets, cx| nets.lifecycle(phase, cx));
    }
    cx.run_until_parked();
    assert_eq!(asked.map(|asked| asked.get()), [1, 1]);
}

fn activated(app: &Entities, cx: &TestAppContext) -> Vec<WindowKey> {
    let told = crate::shell::windows::ACTIVATED.with_borrow_mut(std::mem::take);
    (app.windows).read_with(cx, |windows, _| {
        let key_of = |id| {
            let mut handles = windows.handles().iter();
            handles.find_map(|(key, handle)| (handle.window_id() == id).then_some(*key))
        };
        told.into_iter().filter_map(|(id, _)| key_of(id)).collect()
    })
}

#[gpui_kit::test]
fn in_separate_windows_a_notice_comes_up_in_its_own_window_and_the_control_center_stays(
    cx: &mut TestAppContext,
) {
    let two = noticed("nets-notice-window", cx);
    sign_in_done(&two.a, cx);
    separate_windows(&two, cx);
    for open in [true, false] {
        if !open {
            close(&two.app, two.console, cx);
        }
        for net in [&two.b, &two.a] {
            for _ in ["its window opens", "its window stands"] {
                activated(&two.app, cx);
                banner(&two.app, &chain_of(net, cx), "default", cx);
                let (console, _) = in_front(&two.app, cx);
                assert_eq!(console.is_some(), open, "the control center came or went");
                let took = activated(&two.app, cx);
                assert!(
                    took.iter().all(|key| Some(*key) != console),
                    "the control center covered the notice's window"
                );
                let shown = showing(&two.app, LINKED, cx);
                assert!(
                    shown.iter().any(|(_, on, _)| on == net),
                    "no window shows it"
                );
            }
        }
    }
}

#[gpui_kit::test]
fn in_separate_windows_a_network_noticed_from_a_launcher_leaves_one_control_center(
    cx: &mut TestAppContext,
) {
    let two = noticed("nets-notice-launcher", cx);
    sign_in_done(&two.a, cx);
    separate_windows(&two, cx);
    let launcher = added(&two, cx);
    banner(&two.app, &chain_of(&two.a, cx), "default", cx);
    (two.app.windows).update(cx, |windows, cx| windows.raise_console(cx));
    cx.run_until_parked();
    let left = keys(&two.app, cx);
    let (console, on) = in_front(&two.app, cx);
    assert!(on == two.a, "Open Ducktape showed another network");
    assert_ne!(console, Some(launcher), "the launcher was taken");
    assert!(console.is_some_and(|console| left.contains(&console)));
    let second = console != Some(two.console) && left.contains(&two.console);
    assert!(!second, "two control centers stand");
}

#[gpui_kit::test]
fn add_a_device_closed_on_one_network_is_closed_while_another_has_it_open(cx: &mut TestAppContext) {
    use super::Overlay;
    use ducktape_host::session::Approving;
    let two = two("nets-approve-both", cx);
    sign_in_done(&two.b, cx);
    let on_a = in_a_console_of_its_own(&two, A, cx);
    let overlays = |key: WindowKey, cx: &TestAppContext| {
        (two.app.windows).read_with(cx, |windows, _| windows.own(key).unwrap().overlays.clone())
    };
    for key in [on_a, two.console] {
        overlays(key, cx).update(cx, |it, cx| it.open(Overlay::Approve, cx));
    }
    cx.run_until_parked();
    (two.a.account).update(cx, |account, cx| {
        let found = ducktape_host::session::tests::join_request(vec![7; 32]);
        let mut state = account.get().clone();
        state.approve = Approving::Sent(found.fingerprint());
        account.seed(state, None, Some(found), cx);
    });
    overlays(on_a, cx).update(cx, |it, cx| it.close(Overlay::Approve, cx));
    cx.run_until_parked();
    let left = (two.a.account).read_with(cx, |account, _| account.get().approve.clone());
    assert_eq!(
        left,
        Approving::default(),
        "its approval outlived the close"
    );
}

const C: &str = "http://127.0.0.1:3";

/// Networks B and C as a launch connects them, behind a console whose own network, A, is not reached yet.
fn launched(cx: &mut TestAppContext) -> (Entities, WindowKey, [Net; 2]) {
    cx.executor().allow_parking();
    let app = cx.update(|cx| {
        gpui_kit::init(cx);
        let app = entities(cx);
        Windows::forget_closed(&app.windows, cx);
        app
    });
    let console = (app.windows).update(cx, |windows, cx| {
        windows.open(WindowKind::Console, None, None, cx)
    });
    cx.run_until_parked();
    let behind = [(B, "nets-b"), (C, "nets-c")].map(|(at, network)| {
        let chain = crate::runtime::chain_of(&node(network, 1));
        let net = (app.nets).update(cx, |nets, cx| nets.kept(chain, at.into(), cx));
        reaches(&net, at, network, cx);
        net
    });
    (app, console, behind)
}

fn reaches(net: &Net, at: &str, network: &'static str, cx: &mut TestAppContext) {
    let answering = source(move |_| Ok(node(network, 1))).0;
    (net.session).update(cx, |session, cx| {
        session.connect_through(at.into(), answering, cx)
    });
    cx.run_until_parked();
}

fn seated(net: &Net, cx: &TestAppContext) -> bool {
    (net.account).read_with(cx, |account, _| account.seat().seated())
}

#[gpui_kit::test]
fn a_launch_opens_every_networks_key_on_the_one_answer_the_shown_one_asked_for(
    cx: &mut TestAppContext,
) {
    use ducktape_host::contract::testing::keys_asked_for_test;
    let (app, console, behind) = launched(cx);
    assert!(
        behind.iter().all(|net| !seated(net, cx)),
        "a network no window shows asked for its key"
    );
    assert_eq!(keys_asked_for_test().len(), 0);
    let a = net_of(&app, console, cx);
    reaches(&a, A, "nets-a", cx);
    assert!(seated(&a, cx));
    assert!(
        behind.iter().all(|net| seated(net, cx)),
        "a network waits to be shown before its notices come"
    );
    assert_eq!(keys_asked_for_test().len(), 1, "the person was asked again");
    assert!(net_of(&app, console, cx) == a, "the console moved");
    assert_eq!(
        app.windows
            .read_with(cx, |windows, _| windows.by_window().len()),
        1
    );
}

#[gpui_kit::test]
fn a_refusal_asks_for_no_network_behind_and_the_next_answer_opens_them(cx: &mut TestAppContext) {
    use ducktape_host::contract::testing::{keys_asked_for_test, refuse_keys_for_test};
    refuse_keys_for_test(true);
    let (app, console, behind) = launched(cx);
    let a = net_of(&app, console, cx);
    reaches(&a, A, "nets-a", cx);
    assert_eq!(keys_asked_for_test().len(), 1, "a refusal asked again");
    assert!(behind.iter().all(|net| !seated(net, cx)));
    refuse_keys_for_test(false);
    (a.account).update(cx, |account, cx| _ = account.unlock(cx));
    cx.run_until_parked();
    assert!(seated(&a, cx));
    assert!(behind.iter().all(|net| seated(net, cx)));
    assert_eq!(keys_asked_for_test().len(), 2);
}

#[gpui_kit::test]
fn a_lock_puts_every_network_away_and_one_unlock_opens_them(cx: &mut TestAppContext) {
    use ducktape_host::contract::testing::keys_asked_for_test;
    let (app, console, behind) = launched(cx);
    let a = net_of(&app, console, cx);
    reaches(&a, A, "nets-a", cx);
    (a.account).update(cx, |account, cx| account.lock(cx));
    cx.run_until_parked();
    assert!(!seated(&a, cx));
    assert!(behind.iter().all(|net| !seated(net, cx)), "one stayed open");
    (a.account).update(cx, |account, cx| account.sign_in(cx));
    cx.run_until_parked();
    assert!(seated(&a, cx));
    assert!(
        behind.iter().all(|net| seated(net, cx)),
        "one stayed locked"
    );
    assert_eq!(keys_asked_for_test().len(), 2);
}

#[gpui_kit::test]
fn a_networks_views_wait_until_its_key_opens_or_its_desk_is_read_without_one(
    cx: &mut TestAppContext,
) {
    crate::backend::save_layout(crate::backend::Layout::Sidebar);
    let (app, console, _) = launched(cx);
    let a = net_of(&app, console, cx);
    reaches(&a, A, "nets-a", cx);
    assert!(!a.network.reader_is_to_come(), "its key is open");
    (a.account).update(cx, |account, cx| account.lock(cx));
    cx.run_until_parked();
    assert!(a.network.reader_is_to_come(), "views start behind the lock");
    (a.account).update(cx, |account, cx| account.browse_without_key(cx));
    cx.run_until_parked();
    assert!(!a.network.reader_is_to_come(), "it is read without a key");
    (a.account).update(cx, |account, cx| account.sign_in(cx));
    cx.run_until_parked();
    assert!(!a.network.reader_is_to_come(), "its key is open again");
}

#[gpui_kit::test]
fn a_key_that_asks_for_itself_asks_once_a_window_shows_its_network(cx: &mut TestAppContext) {
    use ducktape_host::contract::testing::{each_key_asks_for_test, keys_asked_for_test};
    each_key_asks_for_test(true);
    let (app, console, [b, c]) = launched(cx);
    let a = net_of(&app, console, cx);
    reaches(&a, A, "nets-a", cx);
    assert_eq!(keys_asked_for_test().len(), 1);
    assert!(!seated(&b, cx) && !seated(&c, cx));
    let on_b = source(|_| Ok(node("nets-b", 1))).0;
    (app.windows).update(cx, |windows, cx| windows.switch_through(B.into(), on_b, cx));
    cx.run_until_parked();
    assert!(net_of(&app, console, cx) == b, "the console is not on B");
    assert!(seated(&b, cx), "B showed and its key did not ask");
    assert!(!seated(&c, cx));
    assert_eq!(keys_asked_for_test().len(), 2);
}

fn worded(line: &str) -> view_wire::methods::NetworkWords {
    use view_wire::methods::{NetworkLine, NetworkSaid, NetworkWords, NumbersWritten};
    NetworkWords {
        languages: Vec::new(),
        said: Some(NetworkSaid {
            language: "en".into(),
            numbers: NumbersWritten {
                plurals: "one: i = 1 and v = 0".into(),
                between: ",".into(),
                zero: "0".into(),
                last: 3,
                others: 3,
                least: 1,
            },
            lines: vec![NetworkLine {
                of: "ducktape-app".into(),
                name: "settings".into(),
                english: "Settings".into(),
                line: line.into(),
            }],
        }),
    }
}

#[gpui_kit::test]
fn the_apps_own_sentences_follow_the_window_in_front_to_its_networks_words(
    cx: &mut TestAppContext,
) {
    use ducktape_host::locale::{self, Tongue};
    let two = two("nets-words", cx);
    cx.update(|cx| locale::choose(Some("en"), cx));
    let genesis = node("nets-a", 1).genesis;
    let says = |cx: &mut TestAppContext| cx.update(|cx| say!(Tongue::of(cx), settings));
    let in_front = |key: WindowKey, cx: &mut TestAppContext| {
        let handle = (two.app.windows).read_with(cx, |windows, _| windows.handles()[&key]);
        cx.update(|cx| handle.update(cx, |_, window, _| window.activate_window()))
            .unwrap();
        cx.run_until_parked();
    };
    in_front(two.console, cx);
    (two.app.known).update(cx, |known, cx| known.says(&genesis, worded("Switches"), cx));
    assert_eq!(says(cx), "Settings", "B has no words of its own");
    in_front(two.popped, cx);
    assert_eq!(says(cx), "Switches", "A's window is in front");
    in_front(two.console, cx);
    assert_eq!(says(cx), "Settings", "A words nothing on B");
}
